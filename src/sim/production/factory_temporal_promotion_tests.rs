//! Issue1317's real cancel/promotion route. Native StartNext4CA60A calls
//! Begin4FA350(force1); offline fallback4FA45B supplies Resume4C9EA0(1).
//! PR1809 already ports that shared behavior. These stock mobile categories
//! protect it through the command/frame and actual Temporal owners.
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::production::{FactoryHolder, ProductionCategory};
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, Simulation, TickLane};

fn frame(runtime: &mut SimRuntime, owner: InternedId, commands: &[Command]) {
    let sim = &mut runtime.simulation;
    let next = sim.session.tick() + 1;
    sim.queue_commands(
        commands
            .iter()
            .cloned()
            .map(|command| CommandEnvelope::new(owner, next, command)),
    );
    let due = sim.take_due_commands();
    runtime
        .advance_frame(&due, 67, TickLane::Ordinary, &mut FrameEffects::default())
        .unwrap();
}

fn fixture(rules: &RuleSet, producer: &str, backup: bool) -> (SimRuntime, InternedId, u64, u64) {
    let mut sim = Simulation::with_seed(0x4FA4_3800);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    sim.set_input_delay_ticks(0);
    let owner = sim.interner.intern("Americans");
    let enemy = sim.interner.intern("Russians");
    for (id, human, cash) in [(owner, true, 10_000), (enemy, true, 0)] {
        let mut house = HouseState::new(id, 0, Some(id), human, cash, 10);
        house.project_country_mults(rules, &sim.interner);
        sim.houses.register(house);
    }
    sim.session.set_current_house_for_test(Some(owner));
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    if rules.object(producer).unwrap().naval {
        crate::sim::arena_fixture::flood(
            &mut sim,
            rules,
            32,
            (12..28).flat_map(|y| (16..30).map(move |x| (x, y))),
        );
    }
    for (name, x, y) in [
        ("GACNST", 5, 5),
        ("GAPOWR", 12, 5),
        ("GAPOWR", 12, 8),
        ("GATECH", 5, 12),
        ("GAPILE", 12, 12),
        ("GAAIRC", 5, 22),
    ] {
        if name != producer {
            sim.spawn_object(name, "Americans", x, y, 0, rules).unwrap();
        }
    }
    let factory = sim
        .spawn_object(producer, "Americans", 20, 14, 0, rules)
        .unwrap();
    if backup {
        sim.spawn_object(producer, "Americans", 20, 22, 0, rules)
            .unwrap();
    }
    let attacker = sim
        .spawn_object("CLEG", "Russians", 14, 20, 0, rules)
        .unwrap();
    (
        SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules.clone())),
        },
        owner,
        factory,
        attacker,
    )
}

#[test]
fn construction_while_the_yard_is_frozen_respects_the_fix_backups_and_manual_hold() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut rules = retail.rules;
    assert!(!rules.ares_form());
    let category = ProductionCategory::Building;
    for (fix, backup, manual) in [
        (false, false, false),
        (true, true, false),
        (true, false, true),
        (true, false, false),
    ] {
        rules.general.fix_original_bugs = fix;
        let label = format!("fix={fix}, backup={backup}, manual={manual}");
        let (mut runtime, owner, yard, attacker) = fixture(&rules, "GACNST", backup);
        let type_id = runtime.simulation.interner.get("GAPOWR").unwrap();
        let holder = FactoryHolder::House(owner, category);
        let state = |runtime: &SimRuntime| {
            let f = runtime
                .simulation
                .production
                .factories()
                .factory(holder)
                .unwrap();
            (f.progress(), f.balance(), f.object().unwrap().entity_id)
        };
        frame(&mut runtime, owner, &[Command::QueueProduction { type_id }]);
        for _ in 0..120 {
            if state(&runtime).0 > 0 {
                break;
            }
            frame(&mut runtime, owner, &[]);
        }
        if manual {
            frame(
                &mut runtime,
                owner,
                &[Command::SuspendProduction { category }],
            );
        }
        let paid = state(&runtime);
        assert!(
            paid.0 > 0 && paid.0 < super::super::PRODUCTION_STEPS && paid.2.is_some(),
            "{label}"
        );
        let spent = runtime.simulation.houses[&owner].economy().spent_credits();
        runtime.simulation.temporal_initiate_warp(
            attacker,
            Some(yard),
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        for _ in 0..20 {
            frame(&mut runtime, owner, &[]);
        }
        let sim = &mut runtime.simulation;
        assert!(
            !sim.entities().get(yard).unwrap().building_online(),
            "{label}"
        );
        let frozen = sim.production.factories().factory(holder).unwrap();
        assert_eq!(frozen.suspended(), manual || (fix && !backup), "{label}");
        if manual || (fix && !backup) {
            assert_eq!(frozen.progress(), paid.0, "{label}");
            assert_eq!(frozen.balance(), paid.1, "{label}");
            assert_eq!(
                sim.houses[&owner].economy().spent_credits(),
                spent,
                "{label}"
            );
        } else {
            assert!(frozen.progress() > paid.0, "{label}");
        }
        Simulation::temporal_let_go(
            &mut sim.substrate,
            &mut sim.houses,
            &mut sim.power_states,
            attacker,
            rules.refreshes_temporal_factories(),
        );
        for _ in 0..20 {
            frame(&mut runtime, owner, &[]);
        }
        let after = state(&runtime);
        assert_eq!(after.2, paid.2, "{label}");
        assert!(
            runtime
                .simulation
                .entities()
                .get(yard)
                .unwrap()
                .building_online(),
            "{label}"
        );
        if manual {
            assert_eq!(after, paid, "{label}");
        } else {
            assert!(after.0 > paid.0 && after.1 < paid.1, "{label}");
        }
    }
}

#[test]
fn a_frozen_yard_holds_shared_defenses() {
    check_frozen_yard(ProductionCategory::Defense, false, false);
}

#[test]
fn a_frozen_yard_holds_its_own_player_queues() {
    for category in [ProductionCategory::Building, ProductionCategory::Defense] {
        check_frozen_yard(category, true, false);
    }
}

#[test]
fn a_frozen_yard_holds_its_ai_factory_without_abandoning_the_order() {
    check_frozen_yard(ProductionCategory::Building, false, true);
}

fn check_frozen_yard(category: ProductionCategory, independent: bool, ai: bool) {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut rules = retail.rules;
    rules.general.per_factory_queues = independent;
    for fix in [false, true] {
        rules.general.fix_original_bugs = fix;
        let (mut runtime, owner, yard, attacker) = fixture(&rules, "GACNST", false);
        let product = if category == ProductionCategory::Defense {
            "GAPILL"
        } else {
            "GAPOWR"
        };
        let type_id = runtime.simulation.interner.get(product).unwrap();
        let holder = if ai {
            let sim = &mut runtime.simulation;
            let holder = FactoryHolder::Building(yard);
            sim.production.create_building_factory(
                yard,
                owner,
                category,
                type_id,
                rules.object(product).unwrap().cost,
            );
            crate::sim::production::factory_lifecycle::start_active_production(
                sim,
                &rules,
                holder,
                type_id,
                &mut FrameEffects::default(),
                false,
            )
            .unwrap();
            holder
        } else {
            frame(&mut runtime, owner, &[Command::QueueProduction { type_id }]);
            if independent {
                FactoryHolder::PlayerBuilding(yard, category)
            } else {
                FactoryHolder::House(owner, category)
            }
        };
        let state = |runtime: &SimRuntime| {
            let sim = &runtime.simulation;
            let factory = sim
                .production
                .factories()
                .factory(holder)
                .expect("held queue");
            (
                factory.progress(),
                factory.balance(),
                factory.object().unwrap().entity_id.unwrap(),
                sim.houses[&owner].economy().spent_credits(),
            )
        };
        for _ in 0..120 {
            if state(&runtime).0 > 0 {
                break;
            }
            frame(&mut runtime, owner, &[]);
        }
        let paid = state(&runtime);
        assert!(paid.0 > 0 && paid.0 < super::super::PRODUCTION_STEPS);
        runtime.simulation.temporal_initiate_warp(
            attacker,
            Some(yard),
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        for _ in 0..20 {
            frame(&mut runtime, owner, &[]);
        }
        let frozen = state(&runtime);
        if independent {
            let slots = crate::sim::production::per_factory::player_factory_slots_for_owner(
                &runtime.simulation,
                &rules,
                "Americans",
            );
            let slot = slots
                .iter()
                .find(|slot| slot.building_id == yard && slot.queue_category == category)
                .unwrap();
            assert_eq!(slot.is_on_hold, fix);
            assert_eq!(slot.eta_frames.is_none(), fix);
        }
        if fix {
            assert_eq!(frozen, paid, "{holder:?}");
        } else {
            assert!(frozen.0 > paid.0, "{holder:?}");
        }
        let sim = &mut runtime.simulation;
        Simulation::temporal_let_go(
            &mut sim.substrate,
            &mut sim.houses,
            &mut sim.power_states,
            attacker,
            rules.refreshes_temporal_factories(),
        );
        for _ in 0..20 {
            frame(&mut runtime, owner, &[]);
        }
        let after = state(&runtime);
        assert_eq!(after.2, paid.2);
        assert!(after.0 > frozen.0 && after.1 < frozen.1 && after.3 > frozen.3);
    }
}

#[test]
fn a_frozen_yard_can_gain_and_lose_a_backup_for_shared_defenses() {
    check_frozen_yard_transition(ProductionCategory::Defense, true);
}

#[test]
fn restoring_power_does_not_resume_a_frozen_yard() {
    check_frozen_yard_transition(ProductionCategory::Building, false);
}

fn check_frozen_yard_transition(category: ProductionCategory, backup: bool) {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut rules = retail.rules;
    rules.general.fix_original_bugs = true;
    let (mut runtime, owner, yard, attacker) = fixture(&rules, "GACNST", false);
    let name = if backup { "GAPILL" } else { "GAPOWR" };
    let type_id = runtime.simulation.interner.get(name).unwrap();
    let progress = |runtime: &SimRuntime| {
        runtime
            .simulation
            .production
            .factories()
            .factory(FactoryHolder::House(owner, category))
            .unwrap()
            .progress()
    };
    frame(&mut runtime, owner, &[Command::QueueProduction { type_id }]);
    for _ in 0..20 {
        frame(&mut runtime, owner, &[]);
    }
    let paid = progress(&runtime);
    assert!(paid > 0);
    runtime.simulation.temporal_initiate_warp(
        attacker,
        Some(yard),
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    frame(&mut runtime, owner, &[]);
    assert_eq!(progress(&runtime), paid);
    if backup {
        let other = runtime
            .simulation
            .spawn_object("GACNST", "Americans", 20, 22, 0, &rules)
            .unwrap();
        for _ in 0..20 {
            frame(&mut runtime, owner, &[]);
        }
        assert!(progress(&runtime) > paid, "a new yard can take over");
        runtime.simulation.techno_limbo_with_rules(other, &rules);
    } else {
        assert!(
            runtime
                .simulation
                .go_building_online(yard, &rules, &mut FrameEffects::default())
        );
    }
    let held = progress(&runtime);
    for _ in 0..20 {
        frame(&mut runtime, owner, &[]);
    }
    assert!(
        runtime
            .simulation
            .entities()
            .get(yard)
            .unwrap()
            .temporal()
            .is_warped()
    );
    assert_eq!(progress(&runtime), held);
    let sim = &mut runtime.simulation;
    Simulation::temporal_let_go(
        &mut sim.substrate,
        &mut sim.houses,
        &mut sim.power_states,
        attacker,
        rules.refreshes_temporal_factories(),
    );
    for _ in 0..20 {
        frame(&mut runtime, owner, &[]);
    }
    assert!(progress(&runtime) > held);
}

#[test]
fn a_frozen_yard_refuses_a_fresh_order_but_keeps_an_already_completed_building() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut rules = retail.rules;
    rules.general.fix_original_bugs = true;
    for ready in [false, true] {
        let (mut runtime, owner, yard, attacker) = fixture(&rules, "GACNST", false);
        let type_id = runtime.simulation.interner.get("GAPOWR").unwrap();
        let held = ready.then(|| {
            crate::sim::production::complete_held_building_for_test(
                &mut runtime.simulation,
                &rules,
                owner,
                type_id,
            )
        });
        runtime.simulation.temporal_initiate_warp(
            attacker,
            Some(yard),
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        frame(&mut runtime, owner, &[]);
        let sim = &mut runtime.simulation;
        assert!(!sim.entities().get(yard).unwrap().building_online());
        if let Some(id) = held {
            let view = sim
                .production
                .factories()
                .view(owner, ProductionCategory::Building)
                .unwrap();
            assert_eq!(view.complete_object().unwrap().entity_id, Some(id));
        } else {
            assert!(matches!(
                crate::sim::production::enqueue_by_type(
                    sim,
                    &rules,
                    "Americans",
                    "GAPOWR",
                    &mut FrameEffects::default(),
                    false,
                ),
                Err(crate::sim::command::CommandRefusal::Prerequisite)
            ));
            assert!(
                sim.production
                    .factories()
                    .active_object(owner, ProductionCategory::Building)
                    .is_none()
            );
        }
    }
}

#[test]
fn retail_mobile_promotion_uses_offline_held_start_and_online_backup() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = retail.rules;
    let native = crate::test_fixture::json("tools/sidebar_oracle/temporal_vehicle_promotion.json");
    let weapon = rules
        .weapon(rules.object("CLEG").unwrap().primary().unwrap())
        .unwrap();
    assert!(
        rules
            .warhead(weapon.warhead.as_deref().unwrap())
            .unwrap()
            .temporal
    );
    for (producer, first, next, category) in [
        ("GAWEAP", "MTNK", "FV", ProductionCategory::Vehicle),
        ("GAPILE", "E1", "ENGINEER", ProductionCategory::Infantry),
        ("GAYARD", "DEST", "AEGIS", ProductionCategory::Ship),
        // Wildcard active-head cancellation is used for the two identical
        // ORCAs: indexed ABANDON would prefer the queued copy natively.
        ("GAAIRC", "ORCA", "ORCA", ProductionCategory::Aircraft),
    ] {
        for backup in [false, true] {
            let label = format!("{producer}/{first}->{next}/online-backup={backup}");
            let control = &native["controls"][usize::from(backup)];
            assert_eq!(control["online_backup"], backup);
            let native_phase = |name: &str| {
                &control["phases"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|phase| phase["name"] == name)
                    .unwrap()["after"]
            };
            let expected_promoted = &native_phase("cancel_mtnk_promote_fv")["factory"];
            let promotion = control["phases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|phase| phase["name"] == "cancel_mtnk_promote_fv")
                .unwrap();
            let calls = promotion["calls"].as_array().unwrap();
            let resume = calls
                .iter()
                .find(|call| call["name"] == "set_production_rate")
                .unwrap();
            // Original byte parameters ignore unrelated upper stack bytes.
            assert_eq!(
                resume["args"][0].as_u64().unwrap() & 255,
                u64::from(!backup)
            );
            let begin = calls
                .iter()
                .find(|call| call["name"] == "begin_production")
                .unwrap();
            assert_eq!(begin["args"][3].as_u64().unwrap() & 255, 1);

            let (mut runtime, owner, factory, attacker) = fixture(&rules, producer, backup);
            let first_id = runtime.simulation.interner.get(first).unwrap();
            let next_id = runtime.simulation.interner.get(next).unwrap();
            let holder = FactoryHolder::House(owner, category);
            frame(
                &mut runtime,
                owner,
                &[
                    Command::QueueProduction { type_id: first_id },
                    Command::QueueProduction { type_id: next_id },
                ],
            );
            for _ in 0..2000 {
                if runtime
                    .simulation
                    .production
                    .factories()
                    .view(owner, category)
                    .unwrap()
                    .progress
                    > 0
                {
                    break;
                }
                frame(&mut runtime, owner, &[]);
            }
            let before = runtime
                .simulation
                .production
                .factories()
                .view(owner, category)
                .unwrap();
            assert_eq!(before.object.unwrap().type_id, first_id, "{label}");
            assert_eq!(before.queue.len(), 1, "{label}");
            assert!(before.progress > 0 && before.progress < 54, "{label}");
            assert!(
                runtime
                    .simulation
                    .strip_keeps(&rules, owner, rules.object(next).unwrap()),
                "{label}: supplied retail base admits the successor before Temporal starts"
            );
            let old_entity = before.object.unwrap().entity_id.unwrap();
            let factory_order = before.construction_order();
            runtime.simulation.temporal_initiate_warp(
                attacker,
                Some(factory),
                &rules,
                None,
                &mut FrameEffects::default(),
            );
            assert!(
                !runtime
                    .simulation
                    .entities()
                    .get(factory)
                    .unwrap()
                    .building_online(),
                "{label}"
            );
            assert!(
                !runtime
                    .simulation
                    .production
                    .factories()
                    .view(owner, category)
                    .unwrap()
                    .suspended,
                "warp alone has no native UpdateFactoryQueue callback: {label}"
            );
            if first == next {
                // Native wildcard Abandon is also the successful mobile
                // delivery caller's queue-promotion boundary, not an input
                // command exposed by the sidebar's indexed cancellation.
                assert!(crate::sim::production::cancel_production_for_owner(
                    &mut runtime.simulation,
                    &rules,
                    "Americans",
                    crate::sim::production::ProductionCancellation::Category(category),
                    false,
                    &mut FrameEffects::default(),
                ));
                frame(&mut runtime, owner, &[]);
            } else {
                frame(
                    &mut runtime,
                    owner,
                    &[Command::CancelProductionByType {
                        type_id: first_id,
                        all: false,
                    }],
                );
            }
            let promoted = runtime
                .simulation
                .production
                .factories()
                .view(owner, category)
                .unwrap_or_else(|| {
                    panic!(
                        "{label}: promoted Factory missing; retained commands={:?}",
                        runtime.simulation.pending_command_snapshot()
                    )
                });
            assert_eq!(promoted.object.unwrap().type_id, next_id, "{label}");
            assert!(promoted.queue.is_empty(), "{label}");
            assert_eq!(
                promoted.construction_order(),
                factory_order,
                "{label}: retained Factory"
            );
            let successor = promoted.object.unwrap().entity_id.unwrap();
            assert_ne!(old_entity, successor, "{label}");
            assert!(
                !runtime.simulation.entities().contains(old_entity),
                "{label}: old head disposed"
            );
            assert_eq!(
                promoted.suspended,
                expected_promoted["suspended"].as_bool().unwrap(),
                "{label}: online-factory decision"
            );
            if backup {
                for _ in 0..1000 {
                    let view = runtime
                        .simulation
                        .production
                        .factories()
                        .view(owner, category)
                        .unwrap();
                    if view.progress > 0 {
                        break;
                    }
                    frame(&mut runtime, owner, &[]);
                }
                assert!(
                    runtime
                        .simulation
                        .production
                        .factories()
                        .view(owner, category)
                        .unwrap()
                        .progress
                        > 0,
                    "{label}: online backup advances"
                );
                frame(
                    &mut runtime,
                    owner,
                    &[Command::QueueProduction { type_id: next_id }],
                );
                let queued = runtime
                    .simulation
                    .production
                    .factories()
                    .view(owner, category)
                    .unwrap();
                assert_eq!(
                    queued.object.unwrap().entity_id,
                    Some(successor),
                    "{label}: running head retained"
                );
                assert_eq!(
                    queued.queue.len(),
                    native_phase("resume_same_fv")["queue"]
                        .as_array()
                        .unwrap()
                        .len(),
                    "{label}: a running cameo click queues, rather than resumes"
                );
                continue;
            }
            let held = runtime.simulation.production.factories().factory(holder).unwrap();
            assert_eq!(held.progress(), 0, "{label}");
            assert_eq!(held.step_timer().duration(), 0, "{label}");
            assert!(held.auto_resume_blocked_for_test(), "Resume1's native latch: {label}");
            if category == ProductionCategory::Vehicle {
                assert_eq!(
                    held.progress() as u64,
                    expected_promoted["stage"].as_u64().unwrap()
                );
                assert_eq!(
                    held.balance() as i64,
                    expected_promoted["balance"].as_i64().unwrap()
                );
                assert_eq!(
                    held.step_timer().duration() as i64,
                    expected_promoted["timer_duration"].as_i64().unwrap()
                );
                assert_eq!(
                    held.auto_resume_blocked_for_test(),
                    expected_promoted["latch"].as_bool().unwrap()
                );
                assert_eq!(
                    runtime.simulation.houses[&owner].economy().credits() as i64,
                    expected_promoted["credits"].as_i64().unwrap()
                );
            }
            let balance = held.balance();
            let wallet = runtime.simulation.houses[&owner].economy().clone();
            for _ in 0..8 {
                frame(&mut runtime, owner, &[]);
            }
            let held = runtime.simulation.production.factories().factory(holder).unwrap();
            assert_eq!(
                (held.progress(), held.balance()),
                (0, balance),
                "{label}: frozen progress/debt"
            );
            assert_eq!(
                *runtime.simulation.houses[&owner].economy(),
                wallet,
                "{label}: frozen spend"
            );
            Simulation::temporal_let_go(
                &mut runtime.simulation.substrate,
                &mut runtime.simulation.houses,
                &mut runtime.simulation.power_states,
                attacker,
                rules.refreshes_temporal_factories(),
            );
            for _ in 0..3 {
                frame(&mut runtime, owner, &[]);
            }
            assert!(
                runtime
                    .simulation
                    .entities()
                    .get(factory)
                    .unwrap()
                    .building_online(),
                "{label}"
            );
            assert!(
                runtime
                    .simulation
                    .production
                    .factories()
                    .view(owner, category)
                    .unwrap()
                    .suspended,
                "release alone does not resume: {label}"
            );
            super::super::super::update_factory_queue(
                &mut runtime.simulation,
                &rules,
                owner,
                category,
                &mut FrameEffects::default(),
            );
            assert!(
                runtime
                    .simulation
                    .production
                    .factories()
                    .view(owner, category)
                    .unwrap()
                    .suspended,
                "forced Resume1 latch survives a later callback: {label}"
            );
            frame(
                &mut runtime,
                owner,
                &[Command::QueueProduction { type_id: next_id }],
            );
            let resumed = runtime
                .simulation
                .production
                .factories()
                .view(owner, category)
                .unwrap();
            assert_eq!(
                resumed.suspended,
                native_phase("resume_same_fv")["factory"]["suspended"]
                    .as_bool()
                    .unwrap(),
                "{label}: same-head PRODUCE resumes"
            );
            assert_eq!(
                resumed.object.unwrap().entity_id,
                Some(successor),
                "{label}: no replacement construction"
            );
            assert!(
                resumed.queue.is_empty(),
                "{label}: resume does not append another copy"
            );
            for _ in 0..1000 {
                if runtime
                    .simulation
                    .production
                    .factories()
                    .view(owner, category)
                    .unwrap()
                    .progress
                    > 0
                {
                    break;
                }
                frame(&mut runtime, owner, &[]);
            }
            assert!(
                runtime
                    .simulation
                    .production
                    .factories()
                    .view(owner, category)
                    .unwrap()
                    .progress
                    > 0,
                "{label}: resumed payment advances"
            );
        }
    }
}

#[test]
fn delivering_the_fourth_harrier_keeps_the_next_order_after_airfield_loss() {
    use crate::map::entities::EntityCategory;
    use crate::sim::command::CommandRefusal;
    use crate::sim::production::{dispatch_production_changes_for_tests, enqueue_by_type};

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let (mut runtime, owner, _, _) = fixture(rules, "GAAIRC", false);
    let category = ProductionCategory::Aircraft;
    let sim = &mut runtime.simulation;
    let jet = sim.intern("ORCA");
    let order = |sim: &mut Simulation| {
        enqueue_by_type(sim, rules, owner, jet, &mut FrameEffects::default(), false)
    };
    let deliver = |sim: &mut Simulation| {
        assert!(
            sim.production
                .factories_mut()
                .test_arm_ready(owner, category)
        );
        assert!(dispatch_production_changes_for_tests(sim, rules));
    };
    for _ in 0..2 {
        order(sim).unwrap();
        deliver(sim);
    }
    let airfield = sim
        .spawn_object("GAAIRC", "Americans", 20, 22, 0, rules)
        .unwrap();
    assert_eq!(sim.houses[&owner].tracking().airport_docks(), 8);
    for _ in 0..3 {
        order(sim).unwrap();
    }
    sim.uninit_with_rules(airfield, rules);
    assert_eq!(sim.houses[&owner].tracking().airport_docks(), 4);
    assert_eq!(order(sim), Err(CommandRefusal::QueueFull));
    // Three active aircraft plus the remaining tail reach the cap.
    // One contact is still free, so the fourth must start immediately.
    deliver(sim);
    let fourth = sim.production.factories().view(owner, category).unwrap();
    assert_eq!(fourth.queue.len(), 1);
    assert!(fourth.is_running());
    let delivered = fourth.object.unwrap().entity_id.unwrap();

    deliver(sim);
    assert_eq!(
        sim.houses[&owner]
            .tracking()
            .active_count(EntityCategory::Aircraft, jet),
        4
    );
    let after = sim
        .production
        .factories()
        .view(owner, category)
        .expect("accepted Harrier survives delivery");
    assert!(after.queue.is_empty());
    let next = after.object.expect("fifth Harrier is in production");
    assert_eq!(next.type_id, jet);
    assert_ne!(next.entity_id.unwrap(), delivered);
    assert!(after.suspended, "all remaining pads are occupied");
    let retained = next.entity_id;
    assert_eq!(order(sim), Err(CommandRefusal::Prerequisite));
    sim.uninit_with_rules(delivered, rules);
    order(sim).unwrap();
    let resumed = sim.production.factories().view(owner, category).unwrap();
    assert!(resumed.is_running());
    assert_eq!(resumed.object.unwrap().entity_id, retained);
    assert!(resumed.queue.is_empty());
    assert_eq!(order(sim), Err(CommandRefusal::QueueFull));
    sim.validate_restored_factory_state(rules).unwrap();
}

/// PerFactoryQueues=yes: the holding yard owns the completed building.
/// Placement's receiver/Birth producer must be that holder even after another
/// yard becomes primary; FindFactory cannot substitute the primary yard.
#[test]
fn per_factory_building_place_birth_uses_exact_holding_yard_receiver() {
    use crate::sim::production::lifecycle_events_tests::{begin_capture, captured, listen_for};
    let Some(retail) =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let mut rules = retail.rules;
    rules.general.per_factory_queues = true;
    let (mut runtime, owner, yard, _attacker) = fixture(&rules, "GACNST", true);
    let other_yard = runtime
        .simulation
        .entities()
        .values()
        .find(|entity| {
            entity.stable_id() != yard
                && runtime.simulation.interner.resolve(entity.type_ref()) == "GACNST"
        })
        .expect("backup yard")
        .stable_id();
    let type_id = runtime.simulation.interner.get("GAPOWR").expect("GAPOWR");
    frame(
        &mut runtime,
        owner,
        &[Command::QueueProduction { type_id }],
    );
    let holder_yard = [yard, other_yard]
        .into_iter()
        .find(|&id| {
            runtime
                .simulation
                .production
                .factories()
                .factory(FactoryHolder::PlayerBuilding(id, ProductionCategory::Building))
                .is_some()
        })
        .expect("per-factory building holder");
    for _ in 0..240 {
        let started = runtime
            .simulation
            .production
            .factories()
            .player_building_view(holder_yard, ProductionCategory::Building)
            .is_some_and(|view| view.object.is_some());
        if started {
            break;
        }
        frame(&mut runtime, owner, &[]);
    }
    let product = runtime
        .simulation
        .production
        .factories()
        .player_building_view(holder_yard, ProductionCategory::Building)
        .and_then(|view| view.object.and_then(|object| object.entity_id))
        .expect("held building entity");
    {
        let factory = runtime
            .simulation
            .production
            .factories_mut_for_test()
            .test_first_mut()
            .expect("per-factory building factory");
        factory.set_progress_for_test(crate::sim::production::PRODUCTION_STEPS);
        factory.set_balance_for_test(0);
    }
    let primary_yard = if holder_yard == yard { other_yard } else { yard };
    runtime
        .simulation
        .production
        .set_primary_factory_for_test(primary_yard);
    listen_for(
        &mut runtime.simulation,
        &[vera20k_wasm_ext_abi::triggers::EVENT_BIRTH],
    );
    begin_capture();
    let (rx, ry) = {
        let yard = runtime.simulation.entities().get(holder_yard).unwrap();
        (
            (yard.position.rx() + 4) as u16,
            yard.position.ry() as u16,
        )
    };
    frame(
        &mut runtime,
        owner,
        &[Command::PlaceReadyBuilding {
            type_id,
            rx,
            ry,
        }],
    );
    let events = captured();
    let birth = events
        .iter()
        .find(|captured| captured.event.kind == vera20k_wasm_ext_abi::triggers::EVENT_BIRTH)
        .expect("placed building raises Birth");
    assert_eq!(
        (birth.event.subject, birth.event.other),
        (product, holder_yard),
        "holding yard {holder_yard} is the receiver, not primary yard {primary_yard}"
    );
    assert!(!runtime.simulation.entities().in_limbo(product));
    assert!(
        runtime
            .simulation
            .production
            .factories()
            .factory(FactoryHolder::PlayerBuilding(
                holder_yard,
                ProductionCategory::Building
            ))
            .is_none(),
        "holding factory releases after placement"
    );
}
