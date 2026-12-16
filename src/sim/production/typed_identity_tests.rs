//! Typed Event4C7128 -> Factory4C9C70 -> paid PLACE4FB0E0 -> Exit443C60.
//! Finished bases, a local retained strip and flat physical cells are scene
//! priors. No Factory progress, held identity, class or movement head is seeded.
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::{ini_parser::IniFile, object_type::ObjectCategory, ruleset::RuleSet};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::anim_class::spawn_anim_object;
use crate::sim::command::{
    Command, CommandEnvelope, PlaceRecord, ProductionEvent, ProductionRecord,
};
use crate::sim::intern::InternedId;
use crate::sim::power_system::PowerState;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::world::cost_of;
use crate::sim::world::encode_place_mobile_record;
use crate::sim::world::encode_production_record;
use crate::sim::world::encode_selected_production_record;
use crate::sim::world::entity_object_type;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::retain_process_state_for_load;
use crate::sim::world::{FrameEffects, Simulation, TickLane};

fn rules(collision: bool) -> RuleSet {
    rules_with(collision, false, true)
}

fn rules_with(collision: bool, ares: bool, cloning_powered: bool) -> RuleSet {
    let vehicles = if collision {
        "0=E1\n1=HOST\n2=SLAV\n3=HORN"
    } else {
        "0=HOST"
    };
    let building_collision = if collision { "3=HORN" } else { "" };
    let switch_lines = if ares {
        "Ares=yes\nPhobos=yes\n"
    } else {
        ""
    };
    let cloning_power_line = if cloning_powered {
        ""
    } else {
        "Cloning.Powered=no\n"
    };
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nBuildSpeed=.1\n{switch_lines}AnimToInfantry=E1\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [InfantryTypes]\n0=E1\n1=SLAV\n[VehicleTypes]\n{vehicles}\n\
         [AircraftTypes]\n0=HORN\n[BuildingTypes]\n0=GAPILE\n1=GAWEAP\n2=VAT\n{building_collision}\n\
         [Animations]\n0=CHANGE\n\
         [E1]\nLocomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\nStrength=125\nCost=200\nSpeed=4\nSight=5\nTechLevel=1\nOwner=Americans\nAmmo=3\n\
         [SLAV]\nLocomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\nStrength=80\nSpeed=4\nStorage=4\n\
         [HORN]\nLocomotor={{4A582746-9839-11d1-B709-00A024DDAFD1}}\nStrength=75\nSpeed=14\nAmmo=1\nSpawned=yes\n\
         [HOST]\nLocomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nStrength=500\nCost=600\nSpeed=4\nTechLevel=1\nOwner=Americans\n\
         Enslaves=SLAV\nSlavesNumber=1\nSpawns=HORN\nSpawnsNumber=1\n\
         SpawnRegenRate=600\nSlaveRegenRate=500\n\
         [GAPILE]\nStrength=1000\nFactory=InfantryType\nOwner=Americans,Russians\n\
         [GAWEAP]\nStrength=1000\nFactory=UnitType\nOwner=Americans\n\
         [VAT]\nStrength=1000\nCloning=yes\nPowered=yes\nPower=-100\n{cloning_power_line}Owner=Americans\n"
    ));
    let art = IniFile::from_str(
        "[E1]\nSequence=GI\n[SLAV]\nSequence=GI\n\
         [GI]\nReady=0,1,0\nWalk=1,1,1\n\
         [GAPILE]\nFoundation=1x1\n[GAWEAP]\nFoundation=1x1\n[VAT]\nFoundation=1x1\n\
         [CHANGE]\nStart=0\nEnd=1\nLoopEnd=1\nRate=900\nMakeInfantry=0\n",
    );
    let mut rules = if ares {
        let processed = crate::rules::native_processing::RulesLayerStack::new(ini.clone())
            .with_ares_mix(true)
            .process_with_fixed_art(&art)
            .unwrap();
        RuleSet::from_processed_rules(&processed).unwrap()
    } else {
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap()
    };
    let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("CHANGE", 2);
    rules.replace_art_registry_for_test(registry);
    // AnimType427F66 stores 900/Rate logic frames, so this declared two-frame
    // animation advances each tick through its ordinary Anim AI owner.
    assert_eq!(
        rules
            .art()
            .anim_runtime_config("CHANGE")
            .unwrap()
            .rate_logic_frames,
        1,
    );
    rules
}

fn world(collision: bool, vat: bool) -> (SimRuntime, InternedId) {
    world_with_rules(rules(collision), vat)
}

fn world_with_rules(rules: RuleSet, vat: bool) -> (SimRuntime, InternedId) {
    let mut sim = Simulation::with_seed(0x4c9c_7000);
    intern_rule_type_ids(&mut sim.interner, &rules);
    tests::install_infantry_delivery_fixture_map(&mut sim);
    let owner = sim.interner.intern("Americans");
    for (id, house, name, x, y) in [
        (1, "Americans", "GAPILE", 14, 14),
        (2, "Americans", "GAWEAP", 22, 14),
        (3, "Russians", "GAPILE", 14, 34),
    ] {
        tests::spawn_structure(&mut sim, &rules, id, house, name, x, y);
        assert!(sim.register_live_object(id));
    }
    if vat {
        tests::spawn_structure(&mut sim, &rules, 4, "Americans", "VAT", 30, 14);
        assert!(sim.register_live_object(4));
    }
    sim.session.set_current_house_for_test(Some(owner));
    sim.resolve_type_handles(&rules);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    (
        SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        },
        owner,
    )
}

fn frame(
    runtime: &mut SimRuntime,
    owner: InternedId,
    commands: &[CommandEnvelope],
) -> Vec<CommandEnvelope> {
    // The app supplies these same retained Factory identities from its strip.
    let visits = runtime
        .simulation
        .production
        .factories()
        .strip_visits_for_test(owner);
    runtime
        .advance_frame(
            commands,
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default().with_production_strip(&visits),
        )
        .unwrap()
        .take_admitted_commands()
}

fn produce(
    runtime: &SimRuntime,
    owner: InternedId,
    family: ObjectCategory,
    name: &str,
    alias: Option<i32>,
) -> CommandEnvelope {
    let rules = &runtime.resources.rules;
    let object = rules.object_in_category(family, name).unwrap();
    let mut selection = ProductionSelection::for_type(rules, object).unwrap();
    if let Some(rtti) = alias {
        selection.rtti = rtti;
        // Packet Naval is independent of the Infantry type's own false flag.
        selection.naval = rtti == 16;
    }
    let record = encode_selected_production_record(
        &runtime.simulation.session,
        &runtime.simulation.houses,
        owner,
        ProductionEvent::Produce,
        selection,
    )
    .unwrap();
    CommandEnvelope::synchronized(record, runtime.simulation.session.tick() + 1)
}

fn held(sim: &Simulation, owner: InternedId, category: ProductionCategory) -> Option<u64> {
    sim.production
        .factories()
        .view(owner, category)?
        .object?
        .entity_id
}

fn assert_type(runtime: &SimRuntime, id: u64, family: ObjectCategory, name: &str) {
    let rules = &runtime.resources.rules;
    let (entity, core) = runtime.simulation.entities().get_with_core(id).unwrap();
    let object = rules.object_in_category(family, name).unwrap();
    assert_eq!(entity.category(), EntityCategory::from(family));
    assert!(std::ptr::eq(
        entity_object_type(&runtime.simulation.interner, entity, rules).unwrap(),
        object
    ));
    assert_eq!(core.health().current(), object.strength);
    assert_eq!(entity.seldom.crushable_facts.crushable(), object.crushable);
    assert_eq!(entity.ammo().map(|ammo| ammo.current()), Some(object.ammo));
    assert_eq!(entity.seldom.type_facts.foundation(), &object.foundation);
    assert_eq!(
        entity
            .locomotor
            .as_ref()
            .map(|locomotor| locomotor.active_kind()),
        Some(object.locomotor)
    );
    if family == ObjectCategory::Infantry {
        assert!(entity.mission_leaf.as_infantry().is_some());
    }
    if family == ObjectCategory::Vehicle {
        assert!(entity.mission_leaf.as_unit().is_some());
    }
}

#[test]
fn typed_duplicate_paid_start_place_and_promotion_preserve_constructor_type() {
    for collision in [false, true] {
        let (mut runtime, owner) = world(collision, false);
        // Object/type RTTI15/16 aliases both select the Infantry array, even
        // when the old name-only API resolves this name to a UnitType.
        let commands = [
            produce(&runtime, owner, ObjectCategory::Infantry, "E1", Some(16)),
            produce(&runtime, owner, ObjectCategory::Infantry, "E1", Some(15)),
        ];
        frame(&mut runtime, owner, &commands);
        let first = held(&runtime.simulation, owner, ProductionCategory::Infantry).unwrap();
        assert_type(&runtime, first, ObjectCategory::Infantry, "E1");
        assert!(runtime.simulation.entities().in_limbo(first));
        assert_eq!(
            runtime
                .simulation
                .production
                .factories()
                .view(owner, ProductionCategory::Infantry)
                .unwrap()
                .queue
                .len(),
            1
        );
        let mut place = false;
        for _ in 0..2048 {
            for event in frame(&mut runtime, owner, &[]) {
                if let Command::SynchronizedRecord { record } = event.payload
                    && let Some(record) = PlaceRecord::decode(&record)
                {
                    assert_eq!(
                        (
                            record.rtti,
                            record.type_index,
                            record.naval,
                            record.x,
                            record.y
                        ),
                        (15, -1, 0, 0, 0)
                    );
                    place = true;
                }
            }
            if !runtime.simulation.entities().in_limbo(first) {
                break;
            }
        }
        assert!(place, "ordinary strip issued native mobile PLACE");
        assert!(!runtime.simulation.entities().in_limbo(first));
        assert_type(&runtime, first, ObjectCategory::Infantry, "E1");
        let next = held(&runtime.simulation, owner, ProductionCategory::Infantry).unwrap();
        assert_ne!(next, first);
        assert_type(&runtime, next, ObjectCategory::Infantry, "E1");
        assert_eq!(
            runtime.simulation.houses[&owner].economy().spent_credits(),
            200
        );
        assert!(
            runtime
                .simulation
                .production
                .factories()
                .view(owner, ProductionCategory::Vehicle)
                .is_none()
        );
    }
    // BuildingDetach44EEAC/44EEB6 retains held index/producer Factory RTTI,
    // with literal Naval0. A broad-name cancellation could hit the Unit queue.
    for backup in [false, true] {
        let (mut runtime, owner) = world(true, false);
        if backup {
            tests::spawn_structure(
                &mut runtime.simulation,
                &runtime.resources.rules,
                4,
                "Americans",
                "GAPILE",
                14,
                22,
            );
            assert!(runtime.simulation.register_live_object(4));
            runtime
                .simulation
                .resolve_type_handles(&runtime.resources.rules);
            assert!(
                runtime
                    .simulation
                    .rebuild_dynamic_navigation(&runtime.resources.rules)
            );
        }
        let commands = [
            produce(&runtime, owner, ObjectCategory::Infantry, "E1", None),
            produce(&runtime, owner, ObjectCategory::Vehicle, "E1", None),
            produce(&runtime, owner, ObjectCategory::Vehicle, "E1", None),
        ];
        frame(&mut runtime, owner, &commands);
        for _ in 0..12 {
            frame(&mut runtime, owner, &[]);
        }
        let infantry = held(&runtime.simulation, owner, ProductionCategory::Infantry).unwrap();
        let vehicle = held(&runtime.simulation, owner, ProductionCategory::Vehicle).unwrap();
        assert_type(&runtime, infantry, ObjectCategory::Infantry, "E1");
        assert_type(&runtime, vehicle, ObjectCategory::Vehicle, "E1");
        let infantry_factory = runtime
            .simulation
            .production
            .factories()
            .factory(FactoryHolder::House(owner, ProductionCategory::Infantry))
            .unwrap();
        assert!(infantry_factory.progress() > 0 && infantry_factory.progress() < PRODUCTION_STEPS);
        let object = runtime
            .resources
            .rules
            .object_in_category(ObjectCategory::Infantry, "E1")
            .unwrap();
        let refund = cost_of(
            &runtime.simulation.interner,
            &runtime.simulation.houses,
            owner,
            object,
            &runtime.resources.rules,
        ) - infantry_factory.balance();
        assert!(refund > 0);
        let vehicle_factory = runtime
            .simulation
            .production
            .factories()
            .factory(FactoryHolder::House(owner, ProductionCategory::Vehicle))
            .unwrap()
            .clone();
        assert_eq!(vehicle_factory.queue().len(), 1);
        let credits = runtime.simulation.houses[&owner].economy().credits();
        runtime.simulation.uninit_with_context(
            1,
            crate::sim::world::UninitContext::new(&runtime.resources.rules),
        );
        if backup {
            assert_eq!(
                held(&runtime.simulation, owner, ProductionCategory::Infantry),
                Some(infantry)
            );
            assert_eq!(
                runtime.simulation.houses[&owner].economy().credits(),
                credits
            );
            runtime.simulation.uninit_with_context(
                4,
                crate::sim::world::UninitContext::new(&runtime.resources.rules),
            );
        }
        assert!(!runtime.simulation.entities().contains(infantry));
        assert!(held(&runtime.simulation, owner, ProductionCategory::Infantry).is_none());
        assert_eq!(
            runtime.simulation.houses[&owner].economy().credits(),
            credits + refund
        );
        assert_eq!(
            runtime
                .simulation
                .production
                .factories()
                .factory(FactoryHolder::House(owner, ProductionCategory::Vehicle)),
            Some(&vehicle_factory)
        );
        assert_eq!(
            held(&runtime.simulation, owner, ProductionCategory::Vehicle),
            Some(vehicle)
        );
        assert_type(&runtime, vehicle, ObjectCategory::Vehicle, "E1");
        let type_id = runtime.simulation.interner.get("E1").unwrap();
        assert_eq!(
            runtime.simulation.houses[&owner]
                .tracking()
                .owned_count(EntityCategory::Infantry, type_id),
            0
        );
        assert_eq!(
            runtime.simulation.houses[&owner]
                .tracking()
                .owned_count(EntityCategory::Unit, type_id),
            1
        );
        validate_restored_factory_state(
            &runtime.simulation.substrate.entities,
            &runtime.simulation.substrate.slave_managers,
            &runtime.simulation.substrate.spawn_managers,
            &runtime.simulation.interner,
            &runtime.simulation.production,
            &runtime.resources.rules,
        )
        .unwrap();
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn typed_duplicate_snapshot_rebind_continues_paid_queue_and_rejects_wrong_identity() {
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::SnapshotProcessState;
    for (family, category) in [
        (ObjectCategory::Infantry, ProductionCategory::Infantry),
        (ObjectCategory::Vehicle, ProductionCategory::Ship),
    ] {
        let mismatched_naval = category == ProductionCategory::Ship;
        let (mut live, owner) = world(true, false);
        let mut commands = [
            produce(&live, owner, family, "E1", None),
            produce(&live, owner, family, "E1", None),
        ];
        if mismatched_naval {
            assert!(
                !live
                    .resources
                    .rules
                    .object_in_category(family, "E1")
                    .unwrap()
                    .naval
            );
            for command in &mut commands {
                let Command::SynchronizedRecord { record } = &mut command.payload else {
                    unreachable!();
                };
                let mut packet = ProductionRecord::decode(record).unwrap();
                // Event4C711B tests the full DWORD; HouseBegin independently
                // puts this nonnaval Unit in its Ship slot4FA573.
                packet.naval = 256;
                packet.write_into(record);
            }
        }
        frame(&mut live, owner, &commands);
        for _ in 0..12 {
            frame(&mut live, owner, &[]);
        }
        let product = held(&live.simulation, owner, category).unwrap();
        assert_type(&live, product, family, "E1");
        let factory = live
            .simulation
            .production
            .factories()
            .view(owner, category)
            .unwrap();
        assert!(factory.progress > 0 && factory.progress < PRODUCTION_STEPS);
        assert_eq!(factory.queue.len(), 1);
        assert!(live.simulation.houses[&owner].economy().spent_credits() > 0);
        // Match native player-load resets of Scenario RNG and the unsaved
        // planner before comparing whole state and continuing both copies.
        live.simulation.scenario_rng = crate::sim::rng::SimRng::new(0);
        live.simulation.reset_planning_after_player_load();
        let rules = &live.resources.rules;
        // Validate player-load admission against the supplied synthetic map
        // hash and this scene's rules/session metadata. Resource-backed app
        // loading remains outside this fixture.
        let bytes = GameSnapshot::save_validated(
            &live.simulation,
            0,
            rules.simulation_config_hash(),
            "typed-build",
            0,
        );
        let mut restored = GameSnapshot::load_validated(
            &bytes,
            0,
            rules.simulation_config_hash(),
            live.simulation.session.map_name(),
        )
        .unwrap()
        .sim;
        retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.map.resolved_terrain,
            &mut restored.map.shared_cell_dummy,
            SnapshotProcessState::Live(&live.simulation),
        );
        restored.restore_after_snapshot_load().unwrap();
        restored.resolve_type_handles(rules);
        restored.rebuild_caches_after_load(
            live.simulation
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .clone(),
            live.simulation.terrain_speed_config().clone(),
            rules,
        );
        assert!(restored.rebuild_dynamic_navigation(rules));
        validate_restored_factory_state(
            &restored.substrate.entities,
            &restored.substrate.slave_managers,
            &restored.substrate.spawn_managers,
            &restored.interner,
            &restored.production,
            rules,
        )
        .unwrap();
        assert_eq!(restored.state_hash(), live.simulation.state_hash());
        // Only malformed decoder inputs are mutated. Loosening Unit's Naval
        // relation must not loosen interned-owner/type/concrete-class/limbo integrity.
        // A different valid House may own a Factory-held limbo product.
        for corruption in 0..4 {
            let mut bad = GameSnapshot::load_validated(
                &bytes,
                0,
                rules.simulation_config_hash(),
                live.simulation.session.map_name(),
            )
            .unwrap()
            .sim;
            bad.resolve_type_handles(rules);
            let invalid_owner = InternedId::from_index(u32::MAX);
            let wrong_type = bad.interner.get("HOST").unwrap();
            let (entity, status) = bad
                .substrate
                .entities
                .get_mut_with_status_for_test(product)
                .unwrap();
            match corruption {
                0 => entity.set_owner_for_test(invalid_owner),
                1 => entity.set_type_ref_for_test(wrong_type),
                2 => entity.set_category_for_test(if family == ObjectCategory::Infantry {
                    EntityCategory::Unit
                } else {
                    EntityCategory::Infantry
                }),
                _ => status.lifecycle_mut_for_test().set_in_limbo_for_test(false),
            }
            assert!(
                validate_restored_factory_state(
                    &bad.substrate.entities,
                    &bad.substrate.slave_managers,
                    &bad.substrate.spawn_managers,
                    &bad.interner,
                    &bad.production,
                    rules
                )
                .is_err()
            );
        }
        let mut restored = SimRuntime {
            simulation: restored,
            resources: std::sync::Arc::new(SimResources::new(rules.clone())),
        };
        let mut finished = false;
        for _ in 0..2048 {
            frame(&mut live, owner, &[]);
            frame(&mut restored, owner, &[]);
            assert_eq!(
                live.simulation.state_hash(),
                restored.simulation.state_hash()
            );
            assert_eq!(
                live.simulation.scenario_rng.logical_state(),
                restored.simulation.scenario_rng.logical_state()
            );
            assert_eq!(
                live.simulation.main_rng.logical_state(),
                restored.simulation.main_rng.logical_state()
            );
            assert_eq!(
                live.simulation.mapgen_rng.logical_state(),
                restored.simulation.mapgen_rng.logical_state()
            );
            let complete = if mismatched_naval {
                live.simulation
                    .production
                    .factories()
                    .view(owner, category)
                    .unwrap()
                    .complete_object()
                    .is_some()
            } else {
                !live.simulation.entities().in_limbo(product)
            };
            if complete {
                finished = true;
                break;
            }
        }
        assert!(finished);
        if mismatched_naval {
            for runtime in [&mut live, &mut restored] {
                // Strip6A8ECB emits the actual object's own Naval=false,
                // while HousePlace4FB140 selects that event's Vehicle slot.
                let record = encode_place_mobile_record(
                    &runtime.simulation.interner,
                    &runtime.simulation.production,
                    &runtime.simulation.session,
                    &runtime.simulation.houses,
                    owner,
                    category,
                    &runtime.resources.rules,
                )
                .unwrap();
                let packet = PlaceRecord::decode(&record).unwrap();
                assert_eq!(
                    (
                        packet.rtti,
                        packet.type_index,
                        packet.naval,
                        packet.x,
                        packet.y
                    ),
                    (1, -1, 0, 0, 0)
                );
                let command =
                    CommandEnvelope::synchronized(record, runtime.simulation.session.tick() + 1);
                frame(runtime, owner, &[command]);
                assert_eq!(held(&runtime.simulation, owner, category), Some(product));
                assert!(held(&runtime.simulation, owner, ProductionCategory::Vehicle).is_none());
                assert!(runtime.simulation.entities().in_limbo(product));
                assert_type(runtime, product, family, "E1");
                // A raw matching-slot wildcard cancels the head, rather than
                // the indexed ABANDON arm that would remove a queued copy.
                let record = encode_selected_production_record(
                    &runtime.simulation.session,
                    &runtime.simulation.houses,
                    owner,
                    ProductionEvent::Abandon,
                    ProductionSelection {
                        rtti: 1,
                        type_index: -1,
                        naval: true,
                    },
                )
                .unwrap();
                let command =
                    CommandEnvelope::synchronized(record, runtime.simulation.session.tick() + 1);
                frame(runtime, owner, &[command]);
                assert!(!runtime.simulation.entities().contains(product));
                assert!(held(&runtime.simulation, owner, category).is_none());
                // StartNext4CA5F5 reissues the popped type's own Naval=false;
                // its successor therefore starts in Vehicle, not the old slot.
                let successor =
                    held(&runtime.simulation, owner, ProductionCategory::Vehicle).unwrap();
                assert_type(runtime, successor, family, "E1");
            }
        }
        let successor_category = if mismatched_naval {
            ProductionCategory::Vehicle
        } else {
            category
        };
        let successor = held(&live.simulation, owner, successor_category).unwrap();
        assert_ne!(successor, product);
        assert_eq!(
            held(&restored.simulation, owner, successor_category),
            Some(successor)
        );
        for runtime in [&live, &restored] {
            assert_type(runtime, successor, family, "E1");
            validate_restored_factory_state(
                &runtime.simulation.substrate.entities,
                &runtime.simulation.substrate.slave_managers,
                &runtime.simulation.substrate.spawn_managers,
                &runtime.simulation.interner,
                &runtime.simulation.production,
                &runtime.resources.rules,
            )
            .unwrap();
        }
        for runtime in [&mut live, &mut restored] {
            let type_id = runtime.simulation.interner.get("E1").unwrap();
            let object = runtime
                .resources
                .rules
                .object_in_category(family, "E1")
                .unwrap();
            let selection =
                ProductionSelection::for_type(&runtime.resources.rules, object).unwrap();
            let record = encode_selected_production_record(
                &runtime.simulation.session,
                &runtime.simulation.houses,
                owner,
                ProductionEvent::Abandon,
                selection,
            )
            .unwrap();
            let command =
                CommandEnvelope::synchronized(record, runtime.simulation.session.tick() + 1);
            frame(runtime, owner, &[command]);
            assert!(!runtime.simulation.entities().contains(successor));
            assert!(held(&runtime.simulation, owner, successor_category).is_none());
            assert_eq!(
                runtime.simulation.houses[&owner]
                    .tracking()
                    .owned_count(EntityCategory::from(family), type_id),
                if mismatched_naval { 0 } else { 1 }
            );
            validate_restored_factory_state(
                &runtime.simulation.substrate.entities,
                &runtime.simulation.substrate.slave_managers,
                &runtime.simulation.substrate.spawn_managers,
                &runtime.simulation.interner,
                &runtime.simulation.production,
                &runtime.resources.rules,
            )
            .unwrap();
        }
        assert_eq!(
            live.simulation.state_hash(),
            restored.simulation.state_hash()
        );
    }
}

#[test]
fn name_only_compatibility_and_shared_creators_keep_their_native_type_families() {
    let (mut runtime, owner) = world(true, true);
    let rules = &runtime.resources.rules;
    assert_eq!(
        rules.object("E1").unwrap().category,
        ObjectCategory::Vehicle
    );
    let type_id = runtime.simulation.interner.get("E1").unwrap();
    let record = encode_production_record(
        &runtime.simulation.interner,
        &runtime.simulation.session,
        &runtime.simulation.houses,
        owner,
        ProductionEvent::Produce,
        type_id,
        rules,
    )
    .unwrap();
    let decoded = crate::sim::command::ProductionRecord::decode(&record).unwrap();
    assert_eq!(decoded.rtti, 40);
    // Semantic QueueProduction remains deliberately name-only.
    let command = CommandEnvelope::new(
        owner,
        runtime.simulation.session.tick() + 1,
        Command::QueueProduction { type_id },
    );
    frame(&mut runtime, owner, &[command]);
    let vehicle = held(&runtime.simulation, owner, ProductionCategory::Vehicle).unwrap();
    assert_type(&runtime, vehicle, ObjectCategory::Vehicle, "E1");
    // Independent typed Infantry production must clone the actual product's
    // type at444A2B, despite the same-name UnitType in the broad registry.
    let command = produce(&runtime, owner, ObjectCategory::Infantry, "E1", None);
    frame(&mut runtime, owner, &[command]);
    let infantry = held(&runtime.simulation, owner, ProductionCategory::Infantry).unwrap();
    for _ in 0..2048 {
        frame(&mut runtime, owner, &[]);
        if !runtime.simulation.entities().in_limbo(infantry) {
            break;
        }
    }
    let copies: Vec<_> = runtime
        .simulation
        .entities()
        .values()
        .filter(|entity| {
            entity.type_ref() == type_id && entity.category() == EntityCategory::Infantry
        })
        .map(|entity| entity.stable_id())
        .collect();
    assert_eq!(copies.len(), 2, "source and ordinary vat copy");
    for id in copies {
        assert_type(&runtime, id, ObjectCategory::Infantry, "E1");
        assert!(!runtime.simulation.entities().in_limbo(id));
    }
    // An ordinary Anim constructor plus its producer's SetOwnerHouse prior,
    // then normal frame AI; no direct MakeInfantry leaf call or completed flag.
    let anim_type = runtime.simulation.interner.intern("CHANGE");
    let anim = spawn_anim_object(
        runtime.simulation.object_placement_scope_depth(),
        &mut runtime.simulation.substrate,
        &mut runtime.simulation.interner,
        &mut runtime.simulation.terrain_objects,
        &runtime.simulation.ore_growth_config,
        &mut runtime.simulation.ore_growth_state,
        &runtime.simulation.session,
        &mut runtime.simulation.scenario_rng,
        &mut runtime.simulation.native_unique_ids,
        &mut runtime.simulation.lifecycle_test_events,
        &mut runtime.simulation.sound_events,
        &mut runtime.simulation.projectiles,
        &mut runtime.simulation.waves,
        &mut runtime.simulation.map.resolved_terrain,
        &runtime.simulation.map.shared_cell_dummy,
        &mut runtime.simulation.map.overlay_grid,
        &mut runtime.simulation.map.smudge_grid,
        &mut runtime.simulation.dirty_cells,
        &mut runtime.simulation.alpha_shapes,
        &runtime.resources.rules,
        crate::sim::components::AnimClassSpawnDescriptor::new(
            anim_type,
            26,
            26,
            crate::util::fixed_math::SIM_HALF,
            crate::util::fixed_math::SIM_HALF,
            0,
        ),
    )
    .unwrap();
    assert!(
        runtime
            .simulation
            .substrate
            .set_anim_owner_house(anim, owner)
    );
    for _ in 0..64 {
        frame(&mut runtime, owner, &[]);
        if runtime.simulation.anim(anim).is_none() {
            break;
        }
    }
    assert!(runtime.simulation.anim(anim).is_none());
    let converted: Vec<_> = runtime
        .simulation
        .entities()
        .values()
        .filter(|entity| {
            entity.type_ref() == type_id && entity.category() == EntityCategory::Infantry
        })
        .map(|entity| entity.stable_id())
        .collect();
    assert_eq!(
        converted.len(),
        3,
        "AnimToInfantry preserved InfantryType creator"
    );
    for id in converted {
        assert_type(&runtime, id, ObjectCategory::Infantry, "E1");
        assert!(!runtime.simulation.entities().in_limbo(id));
    }
    // Known-family constructor children: Enslaves714DD7/67BAC0 and
    // Spawns714E9E/67BD30, both with names also registered as UnitTypes.
    let command = produce(&runtime, owner, ObjectCategory::Vehicle, "HOST", None);
    frame(&mut runtime, owner, &[command]);
    // The preceding name-only vehicle may already have left; HOST can either
    // start immediately or be promoted by its ordinary paid predecessor.
    for _ in 0..2048 {
        let active = held(&runtime.simulation, owner, ProductionCategory::Vehicle).unwrap();
        if runtime.simulation.interner.resolve(
            runtime
                .simulation
                .entities()
                .get(active)
                .unwrap()
                .type_ref(),
        ) == "HOST"
        {
            break;
        }
        frame(&mut runtime, owner, &[]);
    }
    let host = held(&runtime.simulation, owner, ProductionCategory::Vehicle).unwrap();
    assert_type(&runtime, host, ObjectCategory::Vehicle, "HOST");
    runtime.simulation.entities().get(host).unwrap();
    let slaves: Vec<_> = runtime
        .simulation
        .substrate
        .slave_managers
        .get(host)
        .unwrap()
        .slaves()
        .collect();
    let spawns: Vec<_> = runtime
        .simulation
        .spawn_manager(host)
        .unwrap()
        .slots()
        .iter()
        .filter_map(|slot| slot.spawn())
        .collect();
    assert_eq!((slaves.len(), spawns.len()), (1, 1));
    assert_type(&runtime, slaves[0], ObjectCategory::Infantry, "SLAV");
    assert_type(&runtime, spawns[0], ObjectCategory::Aircraft, "HORN");
    assert!(
        runtime
            .simulation
            .entities()
            .get(spawns[0])
            .unwrap()
            .seldom
            .type_facts
            .spawned_non_missile_aircraft()
    );
}

#[test]
fn cloning_powered_controls_the_ares_vat_copy_under_low_power() {
    let mut counts = Vec::new();
    for powered in [true, false] {
        let (mut runtime, owner) = world_with_rules(rules_with(false, true, powered), true);
        assert!(runtime.resources.rules.phobos());
        let vat_type = runtime
            .resources
            .rules
            .object("VAT")
            .expect("the VAT type");
        assert!(vat_type.powered, "the VAT type is powered");
        assert_eq!(vat_type.power_drain(), 100, "the VAT type drains power");
        let mut power = PowerState::default();
        power.set_total_drain_for_test(100);
        power.set_is_low_power_for_test(true);
        runtime
            .simulation
            .power_states
            .map_mut_for_test()
            .insert(owner, power);
        assert_eq!(
            crate::sim::world::building_operational_state(
                &runtime.simulation.substrate.entities,
                &runtime.simulation.interner,
                &runtime.simulation.power_states,
                runtime.simulation.session.binary_frame(),
                4,
                &runtime.resources.rules,
            ),
            Some(false),
            "the low-power VAT is not operational"
        );
        let commands = [produce(
            &runtime,
            owner,
            ObjectCategory::Infantry,
            "E1",
            None,
        )];
        frame(&mut runtime, owner, &commands);
        for _ in 0..2048 {
            frame(&mut runtime, owner, &[]);
        }
        counts.push(
            runtime
                .simulation
                .substrate
                .entities
                .owned_ids(owner, EntityCategory::Infantry)
                .len(),
        );
    }
    assert_eq!(
        counts,
        [1, 2],
        "Cloning.Powered=true blocks the low-power copy; false keeps it"
    );
}

#[test]
fn cloning_powered_false_still_enforces_non_power_operational_gates() {
    let cases: [(&str, fn(&mut crate::sim::world::Simulation, u64)); 4] = [
        ("Construction", |sim, vat| {
            if let Some((_, mut hot)) = sim.substrate.entities.hot_slot_mut_for_test(vat) {
                hot.mission_mut().set_current_for_test(
                    crate::sim::mission::MissionId::from_known(
                        crate::sim::mission::MissionType::Construction,
                    ),
                    0,
                );
            }
        }),
        ("Selling", |sim, vat| {
            if let Some((_, mut hot)) = sim.substrate.entities.hot_slot_mut_for_test(vat) {
                hot.mission_mut().set_current_for_test(
                    crate::sim::mission::MissionId::from_known(
                        crate::sim::mission::MissionType::Selling,
                    ),
                    0,
                );
            }
        }),
        ("EMP", |sim, vat| {
            if let Some(entity) = sim.substrate.entities.get_mut(vat) {
                entity.set_emp_remaining_for_test(500);
            }
        }),
        ("Offline", |sim, vat| {
            if let Some(entity) = sim.substrate.entities.get_mut(vat) {
                entity.set_building_online_for_test(false);
            }
        }),
    ];

    for (label, disable_vat) in cases {
        let (mut runtime, owner) = world_with_rules(rules_with(false, true, false), true);
        // Put the house in low power too — Cloning.Powered=false ignores low
        // power, yet Construction/Selling/EMP/Offline must still block cloning.
        let mut power = PowerState::default();
        power.set_total_drain_for_test(100);
        power.set_is_low_power_for_test(true);
        runtime
            .simulation
            .power_states
            .map_mut_for_test()
            .insert(owner, power);
        disable_vat(&mut runtime.simulation, 4);
        assert_eq!(
            crate::sim::world::building_operational_state_with_power(
                &runtime.simulation.substrate.entities,
                &runtime.simulation.interner,
                &runtime.simulation.power_states,
                runtime.simulation.session.binary_frame(),
                4,
                &runtime.resources.rules,
                false,
            ),
            Some(false),
            "{label} VAT must not be operational even with Cloning.Powered=false"
        );
    }
}
