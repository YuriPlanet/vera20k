use super::*;
use crate::sim::game_entity::EntityStoreFixtures;
use crate::sim::intern::InternedId;
use crate::sim::production::{Factory, PRODUCTION_STEPS, ProductionCategory};

fn factory_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n\
         [InfantryTypes]\n0=SLAV\n1=E1\n\
         [VehicleTypes]\n0=MTNK\n[AircraftTypes]\n0=HORN\n\
         [BuildingTypes]\n0=PARENT\n1=OTHER\n2=DEFENSE\n\
         [PARENT]\nCost=1000\nStrength=2000\nFoundation=1x1\nTechLevel=1\nOwner=Americans\n\
         Enslaves=SLAV\nSlavesNumber=2\nSlaveRegenRate=500\nSlaveReloadRate=25\n\
         [OTHER]\nCost=500\nStrength=1000\nFoundation=1x1\nTechLevel=1\nFactory=BuildingType\n\
         Owner=Americans\n\
         [DEFENSE]\nCost=500\nStrength=1000\nFoundation=1x1\nBuildCat=Combat\nTechLevel=1\n\
         [SLAV]\nStrength=125\nSpeed=4\nStorage=4\n\
         [E1]\nCost=200\nStrength=125\nSpeed=4\nTechLevel=1\n\
         [MTNK]\nCost=700\nStrength=300\nSpeed=6\nTechLevel=1\nSpawns=HORN\nSpawnsNumber=2\n\
         [HORN]\nStrength=75\nSpeed=14\n",
    ))
    .expect("factory restore fixture rules")
}

fn factory_fixture(
    type_name: &str,
    category: ProductionCategory,
) -> (Simulation, RuleSet, InternedId, u64) {
    let rules = factory_rules();
    let mut saved = load_fixture_simulation(true);
    saved.intern_rule_type_ids(&rules);
    saved.resolve_type_handles(&rules);
    let owner = saved.intern("Americans");
    saved
        .houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
    let parent = saved
        .construct_object_limbo_at_height(
            type_name,
            "Americans",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("construct actual held graph");
    let type_id = saved.interner().get(type_name).unwrap();
    let cost = rules.object(type_name).unwrap().cost;
    assert!(
        saved
            .production_mut_for_test()
            .factories_mut_for_test()
            .test_enqueue_kernel(owner, category, type_id, 1, cost,)
    );
    saved
        .production_mut_for_test()
        .factories_mut_for_test()
        .test_factory_mut(owner, category)
        .unwrap()
        .object_mut_for_test()
        .as_mut()
        .unwrap()
        .entity_id = Some(parent);
    saved
        .production_mut_for_test()
        .set_next_enqueue_order_for_test(2);
    (saved, rules, owner, parent)
}

fn prepare_saved(
    saved: &Simulation,
    rules: RuleSet,
    label: &str,
) -> Result<PreparedLoad, PreparedLoadError> {
    let mut state = RunningMatchTestState::running(&rules);
    let directory = isolated_directory(label);
    let repository = SaveRepository::at(&directory);
    let path = repository
        .write_named("factory.bin", &snapshot_bytes(saved, &rules))
        .expect("write matching-header snapshot");
    state.runtime.resources_mut().rules = rules;
    state.runtime.resources_mut().terrain_template = Some(load_fixture_terrain());
    let before = state.baseline();
    let result = PreparedLoad::from_repository(
        LoadPreparationView::from_runtime(
            &repository,
            Some(&state.runtime),
            Some(LOAD_FIXTURE_MAP_HASH),
        ),
        &path,
    );
    assert_eq!(
        state.baseline(),
        before,
        "preparation mutated running match: {label}"
    );
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(&directory).unwrap();
    result
}

#[test]
fn wallet_survives_prepared_load_and_active_cancellation() {
    crate::test_fixture::on_game_stack(wallet_survives_prepared_load_and_active_cancellation_body);
}

fn wallet_survives_prepared_load_and_active_cancellation_body() {
    let rules = factory_rules();
    let mut saved = load_fixture_simulation(true);
    saved.intern_rule_type_ids(&rules);
    saved.resolve_type_handles(&rules);
    let owner = saved.intern("Americans");
    saved
        .houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
    // An on-map factory keeps the held build eligible after restore. Its
    // placement uses the same raw fixture boundary as production replay tests.
    let producer_id = saved.substrate_mut_for_test().allocate_stable_id();
    let producer_type = saved.interner().get("OTHER").unwrap();
    let (mut producer, mut producer_hot) = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
        producer_id,
        0,
        0,
        0,
        0,
        owner,
        crate::sim::combat::Health::new(1000),
        producer_type,
        crate::map::entities::EntityCategory::Structure,
        0,
        5,
        false,
    );
    producer.building_art.set_actually_placed_for_test(true);
    let status = producer_hot.status_mut_for_test();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status.set_in_playfield_for_test(true);
    saved
        .entities_mut_for_test()
        .insert_pair((producer, producer_hot));
    saved
        .entities_mut_for_test()
        .finish_building_construction_for_test(producer_id);
    saved.add_entity_occupancy(producer_id);
    saved.append_house_base_building_for_test(producer_id);
    saved
        .houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .tracking_mut_for_test()
        .set_buildings_for_test(1);
    // Execute the build start before saving: it constructs the held graph and
    // arms its timer. A queue kernel alone is intentionally not a running build.
    assert!(
        crate::sim::production::enqueue_by_type(
            &mut saved,
            &rules,
            "Americans",
            "PARENT",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    // Seed a partially paid held object, then exercise a different live credit
    // writer before saving. The old factory balance could be stale at this edge.
    for _ in 0..5 {
        let mut houses = std::mem::take(saved.houses_mut_for_test());
        saved
            .production_mut_for_test()
            .factories_mut_for_test()
            .test_factory_mut(owner, ProductionCategory::Building)
            .unwrap()
            .advance_one_step(houses.get_mut(&owner).unwrap().economy_mut_for_test());
        *saved.houses_mut_for_test() = houses;
    }
    crate::sim::credit_income::add_credits(saved.houses_mut_for_test(), owner, 123);
    saved
        .houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut_for_test()
        .set_score_for_test(35);
    let expected = saved.houses()[&owner].economy().clone();
    assert!(expected.spent_credits() > 0);
    assert_eq!(expected.credits() + expected.spent_credits(), 50_123);

    let prepared = prepare_saved(&saved, rules, "wallet-authority").expect("prepare current save");
    let mut resources = crate::sim::runtime::SimResources::empty();
    resources.rules = factory_rules();
    let mut runtime = crate::sim::runtime::SimRuntime {
        simulation: Simulation::new(),
        resources: resources.into(),
    };
    prepared.commit_into(&mut runtime);
    assert_eq!(*runtime.simulation.houses()[&owner].economy(), expected);
    let mut reference_resources = crate::sim::runtime::SimResources::empty();
    reference_resources.rules = factory_rules();
    let mut reference = crate::sim::runtime::SimRuntime {
        simulation: saved,
        resources: reference_resources.into(),
    };
    for frame in 0..30 {
        runtime
            .advance_frame(
                &[],
                67,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("restored active frame");
        reference
            .advance_frame(
                &[],
                67,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("uninterrupted active frame");
        assert_eq!(
            runtime.simulation.houses()[&owner].economy(),
            reference.simulation.houses()[&owner].economy(),
            "wallet at resumed frame {frame}"
        );
        assert_eq!(
            runtime.simulation.production().factories(),
            reference.simulation.production().factories(),
            "factory at resumed frame {frame}"
        );
    }
    let resumed = runtime.simulation.houses()[&owner].economy().clone();
    assert!(
        resumed.spent_credits() > expected.spent_credits(),
        "restored production must charge again"
    );
    assert_eq!(resumed.credits() + resumed.spent_credits(), 50_123);
    let factory = runtime
        .simulation
        .production()
        .factories()
        .view(owner, ProductionCategory::Building)
        .expect("active factory retained");
    assert!(factory.progress > 5 && factory.progress < PRODUCTION_STEPS);
    assert!(crate::sim::production::cancel_production_for_owner(
        &mut runtime.simulation,
        &runtime.resources.rules,
        "Americans",
        crate::sim::production::ProductionCancellation::Type {
            type_id: "PARENT".into(),
            naval: false
        },
        false,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert_eq!(
        crate::sim::production::credits_for_owner(&runtime.simulation, "Americans"),
        50_123
    );
    runtime
        .advance_frame(
            &[],
            67,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("restored frame");
    let economy = runtime.simulation.houses()[&owner].economy();
    assert_eq!(economy.credits(), 50_123);
    assert_eq!(economy.spent_credits(), resumed.spent_credits());
    assert_eq!(economy.score(), 35);
}

/// Action36 can transfer a limbo Techno while its original House retains
/// the Factory (6E0B60/7014A0). Resource-aware load must preserve both owners.
#[test]
fn factory_restore_admits_a_transferred_held_techno() {
    let (mut saved, rules, owner, parent) = factory_fixture("E1", ProductionCategory::Infantry);
    let target = saved.intern("OtherHouse");
    saved
        .houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            target,
            1,
            Some(owner),
            false,
            0,
            10,
        ));
    saved.change_owner(parent, target);
    let prepared = prepare_saved(&saved, rules, "factory-transferred-head")
        .expect("valid transferred head survives the resource-aware admission path");
    let restored = &prepared.simulation;
    assert_eq!(restored.entities().get(parent).unwrap().owner(), target);
    assert!(restored.entities().status(parent).unwrap().in_limbo());
    assert_eq!(
        restored
            .production()
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .unwrap()
            .object
            .unwrap()
            .entity_id,
        Some(parent)
    );
    assert!(
        restored
            .production()
            .factories()
            .view(target, ProductionCategory::Infantry)
            .is_none()
    );
}

#[test]
fn factory_restore_preserves_supported_held_states_and_constructor_graphs() {
    for (label, type_name, category) in [
        ("active-tail", "PARENT", ProductionCategory::Building),
        (
            "unpublished-complete",
            "PARENT",
            ProductionCategory::Building,
        ),
        ("ready-building", "PARENT", ProductionCategory::Building),
        ("ready-defense", "DEFENSE", ProductionCategory::Defense),
        (
            "mobile-awaiting-producer",
            "MTNK",
            ProductionCategory::Vehicle,
        ),
        ("absent-house", "E1", ProductionCategory::Infantry),
        ("retained-playfield", "E1", ProductionCategory::Infantry),
        ("unrelated-limbo", "PARENT", ProductionCategory::Building),
        ("empty-registry", "PARENT", ProductionCategory::Building),
    ] {
        let (mut saved, rules, owner, parent) = factory_fixture(type_name, category);
        match label {
            "active-tail" => {
                let type_id = saved.interner().get(type_name).unwrap();
                assert!(
                    !saved
                        .production_mut_for_test()
                        .factories_mut_for_test()
                        .test_enqueue_kernel(owner, category, type_id, 2, 1000)
                );
                saved
                    .production_mut_for_test()
                    .set_next_enqueue_order_for_test(3);
            }
            "unpublished-complete"
            | "ready-building"
            | "ready-defense"
            | "mobile-awaiting-producer" => {
                assert!(
                    saved
                        .production_mut_for_test()
                        .factories_mut_for_test()
                        .test_arm_ready(owner, category)
                );
                if label != "unpublished-complete" {
                    assert!(
                        !crate::sim::production::dispatch_production_changes_for_tests(
                            &mut saved, &rules
                        )
                    );
                    assert!(
                        saved
                            .production()
                            .factories()
                            .view(owner, category)
                            .unwrap()
                            .object
                            .unwrap()
                            .completion_accounted
                    );
                }
            }
            "retained-playfield" => {
                saved
                    .entities_mut_for_test()
                    .status_mut_for_test(parent)
                    .unwrap()
                    .set_in_playfield_for_test(true);
            }
            "absent-house" => {
                saved.houses_mut_for_test().remove_for_test(&owner);
            }
            "unrelated-limbo" => {
                saved
                    .construct_object_limbo_at_height(
                        "MTNK",
                        "Americans",
                        0,
                        0,
                        0,
                        0,
                        &rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap();
            }
            "empty-registry" => {
                *saved.production_mut_for_test().factories_mut_for_test() = Default::default();
            }
            _ => unreachable!(),
        }
        let factories: Vec<Factory> = saved
            .production()
            .factories()
            .iter_insertion_ordered()
            .into_iter()
            .cloned()
            .collect();
        let counts = saved.houses().get(&owner).map(|house| {
            (
                house.tracking().clone(),
                house.economy().credits(),
                house.stats(),
            )
        });
        let identities: Vec<_> = saved
            .entities()
            .iter_with_core()
            .map(|(id, entity, core)| {
                let status = core.status();
                (
                    id,
                    entity.type_ref(),
                    entity.owner(),
                    core.health().current(),
                    status.is_dying(),
                    status.lifecycle(),
                    status.in_playfield(),
                    entity.techno_ctor_random_word(),
                    entity.seldom.spawn_owner_id,
                    saved.spawn_manager(id).map(|manager| {
                        manager
                            .slots()
                            .iter()
                            .map(|slot| slot.spawn())
                            .collect::<Vec<_>>()
                    }),
                    entity.seldom.slave.owner(),
                    saved
                        .slave_manager_record_for_test(entity.stable_id())
                        .cloned()
                        .map(|mut manager| {
                            // SlaveManagerClass::Load (0x6B11AC) leaves the worker
                            // graph and its timers intact and starts the AI timer due.
                            manager.set_for_test(
                                manager.state(),
                                manager.frame(),
                                manager.nodes().to_vec(),
                                crate::sim::timer::CdTimer::started(
                                    saved.session().binary_frame() as i32,
                                    0,
                                ),
                            );
                            manager
                        }),
                )
            })
            .collect();
        let prepared =
            prepare_saved(&saved, rules, label).unwrap_or_else(|error| panic!("{label}: {error}"));
        let restored = &prepared.simulation;
        assert_eq!(
            restored
                .production()
                .factories()
                .iter_insertion_ordered()
                .into_iter()
                .cloned()
                .collect::<Vec<_>>(),
            factories,
            "{label}"
        );
        assert_eq!(
            restored.houses().get(&owner).map(|house| (
                house.tracking().clone(),
                house.economy().credits(),
                house.stats()
            )),
            counts,
            "{label}"
        );
        assert_eq!(
            restored
                .entities()
                .iter_with_core()
                .map(|(id, entity, core)| {
                    let status = core.status();
                    (
                        id,
                        entity.type_ref(),
                        entity.owner(),
                        core.health().current(),
                        status.is_dying(),
                        status.lifecycle(),
                        status.in_playfield(),
                        entity.techno_ctor_random_word(),
                        entity.seldom.spawn_owner_id,
                        restored.spawn_manager(id).map(|manager| {
                        manager
                            .slots()
                            .iter()
                            .map(|slot| slot.spawn())
                            .collect::<Vec<_>>()
                            }),
                        entity.seldom.slave.owner(),
                        restored
                            .slave_manager_record_for_test(entity.stable_id())
                            .cloned(),
                    )
                })
                .collect::<Vec<_>>(),
            identities,
            "{label}"
        );
    }
}

#[test]
fn factory_restore_rejects_inconsistent_roots() {
    for label in [
        "key-owner",
        "idle-owner-index",
        "tail-unknown-type",
        "tail-type-index",
        "tail-category",
        "active-category",
        "duplicate-roots",
        "revealed-root",
        "marked-root",
        "logic-root",
        "missing-entity",
        "key-category",
        "no-identity",
        "unknown-active-type",
        "unknown-held-owner",
        "wrong-type",
        "concrete-category",
        "manager-owned-root",
        "child-root-alias",
        "early-accounting",
    ] {
        let (mut saved, rules, owner, parent) =
            factory_fixture("PARENT", ProductionCategory::Building);
        let category = ProductionCategory::Building;
        let parent_type = saved.interner().get("PARENT").unwrap();
        let other = saved.interner().get("OTHER").unwrap();
        let foreign = saved.intern("Russians");
        let missing = saved.intern("REMOVED_TYPE");
        match label {
            "idle-owner-index" => {
                let invalid_owner = InternedId::from_index(u32::MAX);
                saved
                    .production_mut_for_test()
                    .factories_mut_for_test()
                    .test_enqueue_kernel(invalid_owner, category, parent_type, 3, 1000);
                saved
                    .production_mut_for_test()
                    .factories_mut_for_test()
                    .test_factory_mut(invalid_owner, category)
                    .unwrap()
                    .set_object_for_test(None);
            }
            "tail-unknown-type" | "tail-type-index" | "tail-category" => {
                let queued_type = match label {
                    "tail-unknown-type" => missing,
                    "tail-type-index" => InternedId::from_index(u32::MAX),
                    _ => saved.interner().get("E1").unwrap(),
                };
                assert!(
                    !saved
                        .production_mut_for_test()
                        .factories_mut_for_test()
                        .test_enqueue_kernel(owner, category, queued_type, 2, 200)
                );
            }
            "active-category" => {
                saved
                    .production_mut_for_test()
                    .factories_mut_for_test()
                    .test_first_mut()
                    .unwrap()
                    .object_mut_for_test()
                    .as_mut()
                    .unwrap()
                    .type_id = saved.interner().get("E1").unwrap()
            }
            "duplicate-roots" => {
                saved
                    .production_mut_for_test()
                    .factories_mut_for_test()
                    .test_enqueue_kernel(foreign, category, parent_type, 3, 1000);
                saved
                    .production_mut_for_test()
                    .factories_mut_for_test()
                    .test_factory_mut(foreign, category)
                    .unwrap()
                    .object_mut_for_test()
                    .as_mut()
                    .unwrap()
                    .entity_id = Some(parent);
            }
            "revealed-root" => saved
                .entities_mut_for_test()
                .status_mut_for_test(parent)
                .unwrap()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(false),
            "marked-root" => {
                saved
                    .entities_mut_for_test()
                    .status_mut_for_test(parent)
                    .unwrap()
                    .lifecycle_mut_for_test()
                    .set_cell_marked_for_test(true);
            }
            "logic-root" => saved.set_logic_order_for_test(vec![parent]),
            "missing-entity" => {
                saved
                    .production_mut_for_test()
                    .factories_mut_for_test()
                    .test_first_mut()
                    .unwrap()
                    .object_mut_for_test()
                    .as_mut()
                    .unwrap()
                    .entity_id = Some(u64::MAX)
            }
            "key-owner" => saved
                .production_mut_for_test()
                .factories_mut_for_test()
                .test_first_mut()
                .unwrap()
                .set_owner_for_test(foreign),
            "key-category" => saved
                .production_mut_for_test()
                .factories_mut_for_test()
                .test_first_mut()
                .unwrap()
                .set_category_for_test(ProductionCategory::Infantry),
            "no-identity" => {
                saved
                    .production_mut_for_test()
                    .factories_mut_for_test()
                    .test_first_mut()
                    .unwrap()
                    .object_mut_for_test()
                    .as_mut()
                    .unwrap()
                    .entity_id = None
            }
            "unknown-active-type" => {
                saved
                    .production_mut_for_test()
                    .factories_mut_for_test()
                    .test_first_mut()
                    .unwrap()
                    .object_mut_for_test()
                    .as_mut()
                    .unwrap()
                    .type_id = missing
            }
            "unknown-held-owner" => saved
                .entities_mut_for_test()
                .change_owner(parent, InternedId::from_index(u32::MAX)),
            "wrong-type" => saved
                .entity_mut_for_test(parent)
                .unwrap()
                .set_type_ref_for_test(other),
            "concrete-category" => {
                saved
                    .entity_mut_for_test(parent)
                    .unwrap()
                    .set_category_for_test(crate::map::entities::EntityCategory::Infantry);
            }
            "manager-owned-root" => saved
                .entity_mut_for_test(parent)
                .unwrap()
                .seldom
                .spawn_owner_id
                .set_for_test(Some(parent)),
            "child-root-alias" => {
                let manager = saved.slave_manager_record_mut_for_test(parent).unwrap();
                let mut nodes = manager.nodes().to_vec();
                nodes[0].set_slave_for_test(Some(parent));
                let (state, frame, timer) = (manager.state(), manager.frame(), manager.ai_timer());
                manager.set_for_test(state, frame, nodes, timer);
            }
            "early-accounting" => {
                saved
                    .production_mut_for_test()
                    .factories_mut_for_test()
                    .test_first_mut()
                    .unwrap()
                    .object_mut_for_test()
                    .as_mut()
                    .unwrap()
                    .completion_accounted = true
            }
            _ => unreachable!(),
        }
        // The fixture writes the slave record in the world-owned table; adopt
        // the remaining entity caches so the save carries the inconsistency
        // under test.
        crate::sim::snapshot::adopt_manager_caches_for_test(&mut saved);
        match prepare_saved(&saved, rules, label) {
            Err(PreparedLoadError::FactoryState(_)) => {}
            Err(PreparedLoadError::Restore(SnapshotRestoreError::UnresolvedObjectReference {
                source_registry: "FactoryRegistry",
                ..
            })) if label == "missing-entity" => {}
            // The snapshot's saved-id walk refuses an id past the
            // save's name table before the factory checks run.
            Err(PreparedLoadError::Restore(SnapshotRestoreError::UnknownSavedId(_)))
                if matches!(label, "idle-owner-index" | "tail-type-index") => {}
            // The held object's owner is checked by the entity walk.
            Err(PreparedLoadError::Restore(SnapshotRestoreError::UnknownInternedId {
                field: "owner",
                ..
            })) if label == "unknown-held-owner" => {}
            Err(error) => panic!("{label}: unexpected earlier failure {error}"),
            Ok(_) => panic!("{label}: inconsistent factory was admitted"),
        }
    }
}

/// A Factory with queued types and no object is live state, not a broken save:
/// StartNext4CA5A0's forced Begin (4CA60A) refuses while the only factory
/// building sells, and Factory Save4CA3C0/Load4CA270 keep the queue.
#[test]
fn factory_restore_admits_a_queued_tail_without_an_object() {
    let (mut saved, rules, owner, _) = factory_fixture("PARENT", ProductionCategory::Building);
    let parent_type = saved.interner().get("PARENT").unwrap();
    let factories = saved.production_mut_for_test().factories_mut_for_test();
    factories.test_enqueue_kernel(owner, ProductionCategory::Building, parent_type, 2, 1000);
    factories
        .test_first_mut()
        .unwrap()
        .set_object_for_test(None);
    let view = saved
        .production()
        .factories()
        .view(owner, ProductionCategory::Building)
        .unwrap();
    assert!(view.object.is_none());
    assert_eq!(view.queue.len(), 1);
    if let Err(error) = prepare_saved(&saved, rules, "tail-without-head") {
        panic!("a queued tail without an object must load: {error}");
    }
}
