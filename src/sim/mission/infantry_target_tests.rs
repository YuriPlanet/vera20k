//! Original E1 class setter controls for the native response/Rescue consumer.
//! Reciprocal+2A8 rows and unconsumed timer auxiliary words are excluded;
//! this compares the represented ordinary class receiver, not the whole setter.

use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{Health, TargetKind};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::retask::reset_orders_to_guard;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::passenger::open_topped_passengers_take_target;
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;
use crate::sim::world::order_actor_admits;
use crate::sim::world::order_object_token_admits;
use serde_json::Value;

fn corpus() -> Value {
    let metadata: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/base_defense_response.meta.json",
    ))
    .unwrap();
    assert_eq!(metadata["schema_version"], 1);
    serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/base_defense_response.json",
    ))
    .unwrap()
}

fn target(label: &str) -> Option<TargetKind> {
    match label {
        "null" => None,
        "new_target" => Some(TargetKind::Entity(2)),
        "old_target" => Some(TargetKind::Entity(3)),
        _ => panic!("undeclared native target {label}"),
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn native_infantry_target_assignment_matches_58_ordinary_original_rows() {
    compare_original_infantry_target_rows(TargetConsumer::ClassSetter);
}

#[test]
#[ignore = "slow; CI runs it"]
fn ordered_attack_uses_the_class_setter_for_46_original_infantry_rows() {
    // Event4C7467 calls virtual+3C8 before its destination setter. Replay
    // eligible positive target rows through the production command consumer;
    // the class outputs remain the original51B1F0 execution, not Rust goldens.
    compare_original_infantry_target_rows(TargetConsumer::OrderedAttack);
}

#[test]
fn reset_orders_to_guard_uses_class_setter_for_native_null_rows() {
    // Original70F865 dispatches virtual+3C8 after the class destination clear.
    // These are original51B1F0 outputs, not full ResetOrdersToGuard execution.
    compare_original_infantry_target_rows(TargetConsumer::ResetGuard);
}

#[test]
#[ignore = "slow; CI runs it"]
fn open_topped_passenger_target_clear_uses_class_setter_for_native_null_rows() {
    // Original710550 walks the cargo head and calls each virtual+3C8 at71056C.
    // The saved class receiver rows bound this caller comparison; native full
    // boarding/cargo mutation and contained firing are separate mechanisms.
    compare_original_infantry_target_rows(TargetConsumer::OpenToppedPassenger);
}

#[test]
fn owner_change_uses_class_setter_for_native_null_rows() {
    // Original7014DB/7014E9 run target/destination before the house swap,
    // and70183B dispatches target NULL again on the new owner. The expected
    // class outputs are executed native rows55/56. Full original ChangeOwner
    // lifecycle/mission execution remains unproved by this corpus.
    compare_original_infantry_target_rows(TargetConsumer::OwnerChange);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetConsumer {
    ClassSetter,
    OrderedAttack,
    ResetGuard,
    OpenToppedPassenger,
    OwnerChange,
}

fn compare_original_infantry_target_rows(consumer: TargetConsumer) {
    // Both variants depend on the retail files alone, so each is built once
    // per test process; every consumer gets its own copies.
    let Some(rules) = ["yes", "no"]
        .into_iter()
        .map(|raw| {
            let rules =
                crate::test_fixture::once_per_process(("infantry target rules", raw), || {
                    let (ini, art) = crate::rules::retail_ini_fixture::retail_rules_and_art()?;
                    let mut layers = RulesLayerStack::new(ini);
                    layers.push(
                        RulesLayerKind::Scenario,
                        IniFile::from_str(&format!("[E1]\nDeployFire={raw}\n")),
                    );
                    let mut rules = RuleSet::from_processed_rules(
                        &layers.process_with_fixed_art(&art).unwrap(),
                    )
                    .unwrap();
                    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
                    Some(rules)
                })?;
            Some((raw, rules.with_fresh_serial()))
        })
        .collect::<Option<std::collections::BTreeMap<_, _>>>()
    else {
        return;
    };
    let native = corpus();
    let evidence = &native["infantry_assignment"];
    assert_eq!(evidence["rows"].as_array().unwrap().len(), 61);
    let mut compared = 0;
    for row in evidence["rows"].as_array().unwrap() {
        let before = &row["before"];
        if before["pair2a8"] != "null" {
            continue;
        }
        let input = &row["input"];
        if consumer == TargetConsumer::OrderedAttack
            && (input["health"].as_i64().unwrap() <= 0
                || !matches!(
                    input["target"].as_str().unwrap(),
                    "assign" | "replace" | "same"
                ))
        {
            // A command refuses an inactive source before the class setter;
            // null-target command ordering has a separate event path.
            continue;
        }
        let name = input["name"].as_str().unwrap();
        if matches!(
            consumer,
            TargetConsumer::ResetGuard
                | TargetConsumer::OpenToppedPassenger
                | TargetConsumer::OwnerChange
        ) && !matches!(name, "target_clear" | "target_same_null")
        {
            continue;
        }
        let rules = &rules[input["deploy_fire_raw"].as_str().unwrap()];
        let mut sim = Simulation::new();
        let house = sim.interner.intern("Receiver");
        let (mut actor, actor_hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            10,
            0,
            0,
            house,
            Health::new(input["health"].as_i64().unwrap() as i32),
            sim.interner.intern("E1"),
            EntityCategory::Infantry,
            0,
            0,
            false,
        );
        actor.seldom.tesla_charger = crate::sim::tesla_charging::TeslaCharger::for_test(
            before["byte68e"].as_u64().unwrap() != 0,
        );
        let doing = before["doing"].as_i64().unwrap() as i32;
        actor
            .mission_leaf
            .set_infantry_doing_verified(doing)
            .unwrap();
        actor
            .mission_leaf
            .set_foot_firing_sequence(before["firing_latch"].as_u64().unwrap() as u8);
        actor
            .infantry
            .as_mut()
            .unwrap()
            .set_is_prone_for_test(before["prone"].as_u64().unwrap() != 0);
        let initial_target =
            target(before["target"].as_str().unwrap()).map(|target| match target {
                TargetKind::Entity(id) => TargetKind::Entity(id),
                _ => unreachable!(),
            });
        actor
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![before["path_field"].as_i64().unwrap() as u8, 2, 3]);
        // Original51B1F0 observes the single signed +F8 and retained stage
        // timer/rate. +104 is copied stack data; FC/increment are unobserved
        // by this corpus and do not participate in the class setter.
        let stage_fixture = crate::sim::stage::StageClass::from_native_fixture(
            before["frame"].as_i64().unwrap() as i32,
            0,
            crate::sim::timer::CdTimer::from_raw(
                before["action_timer"][0].as_i64().unwrap() as i32,
                before["action_timer"][2].as_i64().unwrap() as i32,
            ),
            before["action_repeat"].as_i64().unwrap() as i32,
            1,
        );
        let actor_id = actor.stable_id();
        sim.substrate
            .entities
            .insert_with_hot_for_test(actor, actor_hot);
        sim.substrate
            .entities
            .set_falling_for_test(actor_id, input["falling"].as_u64().unwrap() != 0);
        sim.substrate
            .entities
            .status_mut_for_test(actor_id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.substrate
            .entities
            .attack_target_mut_for_test(actor_id)
            .unwrap()
            .set_for_test(initial_target);
        sim.substrate
            .entities
            .install_native_stage_fixture(actor_id, stage_fixture);
        sim.substrate
            .entities
            .passive_scan_mut_for_test(actor_id)
            .unwrap()
            .set_passively_acquired_target_for_test(before["passive"].as_u64().unwrap() != 0);
        for id in [2, 3] {
            let recipient = GameEntity::new_at_frame_zero_for_test(
                id,
                11,
                10,
                0,
                0,
                house,
                Health::new(100),
                sim.interner.intern("MTNK"),
                EntityCategory::Unit,
                0,
                0,
                true,
            );
            sim.substrate.entities.insert_pair(recipient);
            if consumer == TargetConsumer::OrderedAttack {
                // The event admits only out-of-limbo object tokens. This
                // additional caller premise does not change the represented
                // class setter's alive-target results.
                sim.substrate
                    .entities
                    .status_mut_for_test(id)
                    .unwrap()
                    .lifecycle_mut_for_test()
                    .set_in_limbo_for_test(false);
            }
        }
        let requested = match input["target"].as_str().unwrap() {
            "assign" | "replace" | "same" => Some(TargetKind::Entity(2)),
            "clear" | "same_null" => None,
            other => panic!("undeclared setter input {other}"),
        };
        sim.session
            .set_binary_frame_for_test(input["frame"].as_u64().unwrap() as u32);
        sim.scenario_rng = SimRng::new(input["seed"].as_u64().unwrap());
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            row["rng_before"],
            "{name}"
        );
        let main_before = sim.main_rng.logical_state();
        let mapgen_before = sim.mapgen_rng.logical_state();
        if consumer == TargetConsumer::OrderedAttack {
            assert!(
                order_actor_admits(&sim.substrate.entities, 1),
                "{name}: actor admission"
            );
            assert!(
                order_object_token_admits(&sim.substrate.entities, &sim.terrain_objects, 2),
                "{name}: target admission"
            );
            assert!(
                sim.apply_command(
                    "Receiver",
                    &crate::sim::command::Command::Attack {
                        attacker_id: 1,
                        target_id: 2,
                    },
                    Some(rules),
                ),
                "{name}"
            );
        } else {
            match consumer {
                TargetConsumer::ClassSetter => {
                    sim.assign_target_represented(
                        1,
                        requested,
                        rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap();
                }
                TargetConsumer::ResetGuard => {
                    sim.substrate
                        .entities
                        .get_mut(1)
                        .unwrap()
                        .set_archive_target(Some(TargetKind::Entity(3)));
                    sim.substrate
                        .mission_assign_exact(
                            1,
                            MissionId::from_known(MissionType::Attack),
                            sim.session.binary_frame(),
                        )
                        .unwrap();
                    reset_orders_to_guard(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        &mut sim.substrate,
                        &mut sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.object_placement_scope,
                        &mut sim.scenario_rng,
                        &sim.fog,
                        &sim.house_alliances,
                        &mut sim.lifecycle_test_events,
                        &mut sim.sound_events,
                        &*sim.team_script_vm,
                        &sim.houses,
                        &sim.map,
                        &sim.ares_firestorm,
                        &sim.ares_tunnels,
                        &sim.trigger_runtime,
                        1,
                        rules,
                    );
                    sim.apply_call_follow_ups_for_test(rules);
                    let actor = sim.substrate.entities.get(1).unwrap();
                    assert_eq!(actor.archive_target(), None, "{name}: Guard archive");
                    assert_eq!(
                        sim.substrate.entities.mission(1).unwrap().current().known(),
                        Some(MissionType::Guard),
                        "{name}: native70F87B Guard assignment",
                    );
                }
                TargetConsumer::OpenToppedPassenger => {
                    let object = rules.object("BFRT").unwrap();
                    assert!(object.open_topped);
                    let mut cargo =
                        PassengerCargo::new(object.passengers.max(0) as u32, object.size_limit);
                    cargo.board_forced_chain(&[(1, rules.object("E1").unwrap().size)]);
                    let (mut transport, transport_hot) = GameEntity::new_at_frame_zero_for_test(
                        4,
                        10,
                        10,
                        0,
                        0,
                        house,
                        Health::new(object.strength),
                        sim.interner.intern("BFRT"),
                        EntityCategory::Unit,
                        0,
                        0,
                        true,
                    );
                    transport.set_passenger_role_for_test(PassengerRole::transport(cargo));
                    sim.substrate
                        .entities
                        .insert_with_hot_for_test(transport, transport_hot);
                    open_topped_passengers_take_target(
                        &sim.substrate.entities,
                        &mut sim.substrate.call_follow_ups,
                        &sim.substrate.voxel_anims,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.house_alliances,
                        &sim.houses,
                        &sim.map,
                        4,
                        requested,
                        rules,
                    );
                    sim.apply_call_follow_ups_for_test(rules);
                }
                TargetConsumer::OwnerChange => {
                    let new_owner = sim.interner.intern("NewOwner");
                    for owner in [house, new_owner] {
                        sim.houses
                            .register(HouseState::new(owner, 0, None, true, 0, 10));
                    }
                    sim.change_owner_with_rules(
                        1,
                        new_owner,
                        rules,
                        None,
                        &mut crate::sim::world::FrameEffects::default(),
                    );
                    assert_eq!(
                        sim.substrate.entities.get(1).unwrap().owner(),
                        new_owner,
                        "{name}: Rust caller ownership transfer",
                    );
                }
                TargetConsumer::OrderedAttack => unreachable!(),
            }
        }

        let after = &row["after"];
        let actor = sim.substrate.entities.get(1).unwrap();
        let leaf = actor.mission_leaf.as_infantry().unwrap();
        assert_eq!(
            actor.seldom.tesla_charger.is_active(),
            after["byte68e"].as_u64().unwrap() != 0,
            "{name}: native Foot+68E through {consumer:?}",
        );
        assert_eq!(
            leaf.doing(),
            after["doing"].as_i64().unwrap() as i32,
            "{name}"
        );
        assert_eq!(
            leaf.firing_sequence_latch(),
            after["firing_latch"].as_u64().unwrap() as u8,
            "{name}",
        );
        assert_eq!(
            sim.substrate.entities.attack_target_of(1),
            target(after["target"].as_str().unwrap()),
            "{name}",
        );
        assert_eq!(
            sim.substrate
                .entities
                .passive_scan(actor.stable_id())
                .unwrap()
                .acquired(),
            after["passive"].as_u64().unwrap() != 0,
            "{name}",
        );
        assert_eq!(
            actor.infantry.as_ref().unwrap().is_prone(),
            after["prone"].as_u64().unwrap() != 0,
            "{name}",
        );
        let stage = sim.substrate.entities.stage(actor.stable_id()).unwrap();
        assert_eq!(
            stage.value(),
            after["frame"].as_i64().unwrap() as i32,
            "{name}",
        );
        assert_eq!(
            [
                stage.timer().start_frame(),
                stage.timer().duration(),
                stage.rate(),
            ],
            [
                after["action_timer"][0].as_i64().unwrap() as i32,
                after["action_timer"][2].as_i64().unwrap() as i32,
                after["action_repeat"].as_i64().unwrap() as i32,
            ],
            "{name}: native stage timer/rate",
        );
        let head = actor
            .navigation
            .path_replay()
            .remaining_directions()
            .first()
            .copied();
        let expected_head = (after["path_field"].as_i64().unwrap() != -1)
            .then(|| after["path_field"].as_u64().unwrap() as u8);
        // This receipt ends at Assign_Target51B1F0. An ordered event then
        // calls the class NULL destination, which can separately clear Path[0]
        // even when Assign_Target refused (AI Doing27..30,51AD11). Its path
        // writes/refusal are compared by walk_percell_stop; the target-only
        // intermediate head is not a golden for the whole event's suffix.
        if consumer != TargetConsumer::OrderedAttack {
            assert_eq!(head, expected_head, "{name}");
        }
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            row["rng_after"],
            "{name}"
        );
        assert_eq!(sim.main_rng.logical_state(), main_before, "{name}: Main");
        assert_eq!(
            sim.mapgen_rng.logical_state(),
            mapgen_before,
            "{name}: MapGen"
        );
        compared += 1;
    }
    assert_eq!(
        compared,
        match consumer {
            TargetConsumer::ClassSetter => 58,
            TargetConsumer::OrderedAttack => 46,
            TargetConsumer::ResetGuard
            | TargetConsumer::OpenToppedPassenger
            | TargetConsumer::OwnerChange => 2,
        }
    );
}
