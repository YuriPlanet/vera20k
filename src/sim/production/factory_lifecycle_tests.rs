//! Production lifecycle scenarios: registry decisions must finish their held
//! object graph, accounting and successor work before returning to the caller.

use super::tests::spawn_structure;
use super::{ProductionCategory, cancel_production_for_owner, enqueue_by_type};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::world::encode_production_record;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::retain_process_state_for_load;
use crate::sim::{intern::InternedId, rng::SimRng, world::Simulation};

pub(super) use super::lifecycle_fixture::{
    held_id, manager_ini, manager_rules, world, world_with,
};

fn capture_offline_structure(
    mode: crate::sim::scenario_session::ScenarioGameMode,
    passive: bool,
    derelict: bool,
    structure: &str,
) -> Option<(crate::sim::runtime::SimRuntime, InternedId, u64, u64)> {
    use crate::map::entities::parse_map_entities;
    use crate::sim::command::Command;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::{FrameEffects, TickLane};

    let (mut runtime, owner, original) = retail_barracks_sale_runtime(false, false, 50_000)?;
    let resources = runtime.resources.clone();
    let rules = &resources.rules;
    let sim = &mut runtime.simulation;
    let neutral = sim.intern("Neutral");
    let mut house = HouseState::new(neutral, 1, Some(neutral), false, 0, 10);
    house.set_multiplay_passive_for_test(passive);
    sim.houses.register(house);
    let mut map_ini = format!("[Structures]\n0=Neutral,{structure},60,24,23,0,None,0,0,0\n");
    if derelict {
        map_ini.push_str("[VeraDerelicts]\n0=yes");
    }
    let structures = parse_map_entities(&IniFile::from_str(&map_ini), 4);
    let captured = sim.next_stable_object_id();
    assert_eq!(sim.spawn_from_map(&structures, Some(rules)), 1);
    assert_eq!(sim.entities().get(captured).unwrap().owner(), neutral);
    assert!(!sim.entities().get(captured).unwrap().building_online());
    sim.session.set_game_mode(mode);
    let engineer = sim
        .spawn_object("SENGINEER", "Russians", 24, 26, 0, rules)
        .unwrap();
    assert!(sim.rebuild_dynamic_navigation(rules));
    assert!(sim.apply_command(
        "Russians",
        &Command::CaptureBuilding {
            engineer_id: engineer,
            target_building_id: captured
        },
        Some(rules)
    ));
    for _ in 0..600 {
        if runtime.simulation.entities().get(captured).unwrap().owner() == owner {
            break;
        }
        runtime
            .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
    }
    let sim = &mut runtime.simulation;
    assert_eq!(
        sim.entities().get(captured).unwrap().owner(),
        owner,
        "engineer capture"
    );
    Some((runtime, owner, original, captured))
}

/// The original's production lines are objects: a new one takes an object ID
/// before what it builds. A queued item adds none, and a line that ended is
/// new again.
#[test]
fn a_recorded_matchs_new_production_line_takes_an_object_id() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    use crate::sim::native_identity::NativeUniqueIdCursor;
    let recording = RecordingRules::new(CncnetClient::V9_5_3);
    for (recording, per_line) in [(None, 0), (Some(recording), 1)] {
        let (mut sim, mut rules, owner) = super::lifecycle_fixture::world(5);
        rules.set_recording_for_test(recording);
        sim.native_unique_ids = Some(NativeUniqueIdCursor::from_saved_prefix(500));
        let mut spent = |sim: &mut Simulation, type_id: &str| {
            let before = sim.native_unique_ids.as_ref().unwrap().value();
            enqueue_by_type(sim, &rules, owner, type_id, &mut Default::default(), false).unwrap();
            sim.native_unique_ids.as_ref().unwrap().value() - before
        };
        assert_eq!(spent(&mut sim, "E1"), 1 + per_line);
        assert_eq!(spent(&mut sim, "E1"), 0);
        assert_eq!(spent(&mut sim, "GAPOWR"), 1 + per_line);
        // A line that only lost its product is not a new one.
        let line = super::FactoryHolder::House(owner, ProductionCategory::Building);
        let mut lines = sim.production.edit_factories();
        lines.reset_for_abandon(line, 0);
        lines.finish_abandon(line);
        assert_eq!(spent(&mut sim, "GAPOWR"), 1);
        sim.production
            .edit_factories()
            .remove_factory(super::FactoryHolder::House(
                owner,
                ProductionCategory::Infantry,
            ));
        assert_eq!(spent(&mut sim, "E1"), 1 + per_line);
    }
}

#[test]
fn offline_authored_enemy_and_campaign_barracks_keep_their_power_state() {
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};
    for (mode, passive, derelict) in [
        (Skirmish, true, false),
        (Skirmish, false, true),
        (Campaign, true, true),
    ] {
        let Some((runtime, _, _, captured)) =
            capture_offline_structure(mode, passive, derelict, "NAHAND")
        else {
            return;
        };
        assert!(
            !runtime
                .simulation
                .entities()
                .get(captured)
                .unwrap()
                .building_online(),
            "{mode:?}, passive={passive}, derelict={derelict}"
        );
    }
}

/// #5619: a paid Conscript must exit the captured primary, even when the map
/// starts that barracks offline and the player already has a working barracks.
#[test]
fn captured_derelict_primary_barracks_delivers_infantry() {
    use crate::sim::command::Command;
    use crate::sim::scenario_session::ScenarioGameMode::Skirmish;
    use crate::sim::world::{FrameEffects, TickLane};

    let Some((mut runtime, owner, original, captured)) =
        capture_offline_structure(Skirmish, true, true, "NAHAND")
    else {
        return;
    };
    let resources = runtime.resources.clone();
    let rules = &resources.rules;
    let sim = &mut runtime.simulation;
    if !sim.production.is_primary_factory(original) {
        assert!(sim.apply_command(
            "Russians",
            &Command::TogglePrimaryFactory {
                entity_id: original
            },
            Some(rules)
        ));
    }
    assert!(sim.apply_command(
        "Russians",
        &Command::TogglePrimaryFactory {
            entity_id: captured
        },
        Some(rules)
    ));
    assert!(sim.production.is_primary_factory(captured));
    assert!(!sim.production.is_primary_factory(original));
    assert!(sim.apply_command(
        "Russians",
        &Command::QueueProduction {
            type_id: sim.interner.get("E2").unwrap()
        },
        Some(rules)
    ));
    let category = ProductionCategory::Infantry;
    let product = sim
        .production
        .factories()
        .view(owner, category)
        .unwrap()
        .object
        .unwrap()
        .entity_id
        .unwrap();
    for _ in 0..1500 {
        let sim = &mut runtime.simulation;
        if !sim.entities().in_limbo(product) {
            break;
        }
        let visits = sim.production.factories().strip_visits_for_test(owner);
        runtime
            .advance_frame(
                &[],
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default().with_production_strip(&visits),
            )
            .unwrap();
    }
    let sim = &runtime.simulation;
    let (conscript, conscript_status) = sim.entities().get_with_status(product).unwrap();
    assert!(!conscript_status.in_limbo());
    assert!(sim.houses[&owner].economy().spent_credits() > 0);
    let exit = (conscript.position.rx(), conscript.position.ry());
    assert!(
        exit == (25, 24),
        "Conscript exited at {exit:?}; captured barracks is at (24,23), original at (14,10)"
    );
}

/// #5619: a war factory taken from the passive house must come online and run
/// the vehicle queue, exactly as the barracks does for infantry.
#[test]
fn captured_derelict_primary_factory_builds_vehicles() {
    use crate::sim::command::Command;
    use crate::sim::scenario_session::ScenarioGameMode::Skirmish;
    use crate::sim::world::{FrameEffects, TickLane};

    let Some((mut runtime, owner, _, captured)) =
        capture_offline_structure(Skirmish, true, true, "NAWEAP")
    else {
        return;
    };
    let resources = runtime.resources.clone();
    let rules = &resources.rules;
    let sim = &mut runtime.simulation;
    assert!(
        sim.entities().get(captured).unwrap().building_online(),
        "a captured derelict war factory comes online"
    );
    if !sim.production.is_primary_factory(captured) {
        assert!(sim.apply_command(
            "Russians",
            &Command::TogglePrimaryFactory {
                entity_id: captured
            },
            Some(rules)
        ));
    }
    assert!(sim.production.is_primary_factory(captured));
    assert!(sim.apply_command(
        "Russians",
        &Command::QueueProduction {
            type_id: sim.interner.get("MTNK").unwrap()
        },
        Some(rules)
    ));
    let category = ProductionCategory::Vehicle;
    for _ in 0..600 {
        let progress = runtime
            .simulation
            .production
            .factories()
            .view(owner, category)
            .map_or(0, |view| view.progress);
        if progress > 0 {
            break;
        }
        runtime
            .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
    }
    let sim = &runtime.simulation;
    let view = sim
        .production
        .factories()
        .view(owner, category)
        .expect("the captured war factory holds the vehicle queue");
    assert!(
        view.progress > 0,
        "the captured war factory must run the vehicle queue"
    );
}

/// #5619: a derelict Battle Lab has no factory of its own, so a capture rule
/// written around factory types leaves it dark — and paying no power for the
/// tech it still grants. Any derelict must come back online.
#[test]
fn captured_derelict_battle_lab_comes_online() {
    use crate::sim::scenario_session::ScenarioGameMode::Skirmish;

    let Some((runtime, _, _, captured)) = capture_offline_structure(Skirmish, true, true, "NATECH")
    else {
        return;
    };
    assert!(
        runtime
            .simulation
            .entities()
            .get(captured)
            .unwrap()
            .building_online(),
        "a captured derelict Battle Lab comes online"
    );
}

/// #5619: GoOffline452360 admits only positive drain or `Powered=` types, so
/// a map `derelict` Construction Yard cannot be darkened at all. It stands
/// online from the start and needs no capture restore — unlike the barracks,
/// war factory and Battle Lab, which all drain power.
#[test]
fn a_derelict_construction_yard_stands_online() {
    use crate::map::entities::parse_map_entities;
    use crate::sim::house_state::HouseState;
    use crate::sim::scenario_session::ScenarioGameMode::Skirmish;

    let Some((mut runtime, _, _)) = retail_barracks_sale_runtime(false, false, 50_000) else {
        return;
    };
    let resources = runtime.resources.clone();
    let rules = &resources.rules;
    let sim = &mut runtime.simulation;
    let neutral = sim.intern("Neutral");
    let mut house = HouseState::new(neutral, 1, Some(neutral), false, 0, 10);
    house.set_multiplay_passive_for_test(true);
    sim.houses.register(house);
    let structures = parse_map_entities(
        &IniFile::from_str(
            "[Structures]\n0=Neutral,NACNST,60,24,23,0,None,0,0,0\n[VeraDerelicts]\n0=yes",
        ),
        4,
    );
    let captured = sim.next_stable_object_id();
    assert_eq!(sim.spawn_from_map(&structures, Some(rules)), 1);
    sim.session.set_game_mode(Skirmish);
    assert!(
        sim.entities().get(captured).unwrap().building_online(),
        "the map's offline column cannot darken a zero-drain Construction Yard"
    );
}

/// Original Record_Last_Built4FB6B0 controls supply actor/type layouts and
/// existing Counter capacity as priors. This compares its four last-type slots,
/// the existing aggregate built total and all three complete RNG states.
/// Place_Production, CreateSound, House+246/timer and a full production world
/// are outside this comparison.
#[test]
#[ignore = "slow; CI runs it"]
fn record_last_built_matches_native_class_slots_score_gate_and_rng() {
    use crate::rules::object_type::ObjectCategory;
    use crate::sim::house_state::HouseState;

    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_build_type_events.json",
    ))
    .expect("original built-type controls");
    let native = &corpus["record_last_built"];
    let rows = native["controls"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    let categories = [
        (ObjectCategory::Building, "building"),
        (ObjectCategory::Vehicle, "vehicle"),
        (ObjectCategory::Infantry, "infantry"),
        (ObjectCategory::Aircraft, "aircraft"),
    ];
    let built_total = |state: &serde_json::Value| {
        state["built_counters"]
            .as_object()
            .unwrap()
            .values()
            .map(|counter| counter["total"].as_u64().unwrap())
            .sum::<u64>()
    };
    for dont_score in [false, true] {
        // Names are explicit corpus constructor inputs. Apply DontScore through
        // the actual retail startup/mode/map reader, rather than mutating types.
        let patch = categories
            .into_iter()
            .map(|(_, name)| {
                let type_name = native["type_constructor_defaults"][name]["name"]
                    .as_str()
                    .unwrap();
                format!(
                    "[{type_name}]\nDontScore={}\n",
                    if dont_score { "yes" } else { "no" }
                )
            })
            .collect::<String>();
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
            &IniFile::from_str(&patch),
        ) else {
            return;
        };
        let rules = &retail.rules;
        for (category, name) in categories {
            let row = rows
                .iter()
                .find(|row| {
                    row["category"].as_str() == Some(name)
                        && row["dont_score"].as_bool() == Some(dont_score)
                })
                .expect("one native control for each category and DontScore value");
            let type_prior = &native["type_constructor_defaults"][name];
            let type_name = type_prior["name"].as_str().unwrap();
            let native_type_index =
                i32::try_from(row["native_type_index"].as_i64().unwrap()).unwrap();
            assert_eq!(type_prior["array_index"], row["native_type_index"]);
            let ty = rules.object(type_name).unwrap();
            assert_eq!(ty.category, category);
            assert_eq!(ty.dont_score, dont_score);
            assert_eq!(
                rules.type_array_index(category, type_name),
                Some(native_type_index)
            );

            let mut sim = Simulation::with_seed(0);
            intern_rule_type_ids(&mut sim.interner, rules);
            sim.resolve_type_handles(rules);
            let owner = sim.interner.intern("Americans");
            sim.houses
                .register(HouseState::new(owner, 0, None, true, 0, 10));
            let product = sim
                .construct_object_limbo_at_height(
                    type_name,
                    "Americans",
                    0,
                    0,
                    0,
                    0,
                    rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("the comparison's supplied actor/type prior");
            let object =
                super::factory_lifecycle::BuiltObject::capture(&sim.substrate.entities, product);
            for (slot, slot_name) in categories {
                assert_eq!(
                    i64::from(sim.houses[&owner].last_built_type_index(slot)),
                    row["before"]["last_built"][slot_name].as_i64().unwrap(),
                    "{name}, DontScore={dont_score}, before {slot_name}"
                );
            }
            assert_eq!(
                u64::from(sim.houses[&owner].stats().built()),
                built_total(&row["before"])
            );
            let before = &row["observation"]["rng_before"];
            sim.scenario_rng =
                SimRng::from_native_state_hex_for_test(before["scenario"].as_str().unwrap());
            sim.main_rng = SimRng::from_native_state_hex_for_test(before["main"].as_str().unwrap());
            sim.mapgen_rng =
                SimRng::from_native_state_hex_for_test(before["mapgen"].as_str().unwrap());

            super::factory_lifecycle::record_last_built(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                rules,
                owner,
                object,
            );

            for (slot, slot_name) in categories {
                assert_eq!(
                    i64::from(sim.houses[&owner].last_built_type_index(slot)),
                    row["after"]["last_built"][slot_name].as_i64().unwrap(),
                    "{name}, DontScore={dont_score}, after {slot_name}"
                );
            }
            assert_eq!(
                u64::from(sim.houses[&owner].stats().built()),
                built_total(&row["after"]),
                "{name}, DontScore={dont_score}"
            );
            let after = &row["observation"]["rng_after"];
            for (stream, state) in [
                ("scenario", sim.scenario_rng.native_state_hex()),
                ("main", sim.main_rng.native_state_hex()),
                ("mapgen", sim.mapgen_rng.native_state_hex()),
            ] {
                assert_eq!(
                    state,
                    after[stream].as_str().unwrap(),
                    "{name}, DontScore={dont_score}, {stream} RNG"
                );
            }
        }
    }
}

/// A stock, settled barracks prior for ordinary paid production and SELL.
/// The real theater SHP binder supplies sale control; this fixture never
/// arms a Factory, completion flag or BuildingDown stage.
pub(super) fn retail_barracks_sale_runtime(
    second_barracks: bool,
    radar: bool,
    initial_credits: i32,
) -> Option<(crate::sim::runtime::SimRuntime, InternedId, u64)> {
    use crate::sim::house_state::HouseState;
    use crate::sim::runtime::{SimResources, SimRuntime};

    let mut rules =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?.rules;
    let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    crate::map::theater::load_theater(&mut assets, "TEMPERATE");
    rules.bind_building_buildup_assets(&assets, "TEMPERATE");
    assert!(rules.has_buildup("NAHAND"));
    let mut sim = Simulation::with_seed(0x5091_4000);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    super::tests::install_infantry_delivery_fixture_map(&mut sim);
    let owner = sim.interner.intern("Russians");
    let mut house = HouseState::new(owner, 0, Some(owner), true, initial_credits, 10);
    house.project_country_mults(&rules, &sim.interner);
    sim.houses.register(house);
    sim.session.set_current_house_for_test(Some(owner));
    let mut buildings = vec![("NACNST", 5, 10), ("NAHAND", 14, 10), ("NAPOWR", 23, 10)];
    if radar {
        buildings.push(("NARADR", 30, 10));
    }
    if second_barracks {
        buildings.push(("NAHAND", 14, 20));
    }
    for (index, (name, x, y)) in buildings.into_iter().enumerate() {
        let id = index as u64 + 1;
        spawn_structure(&mut sim, &rules, id, "Russians", name, x, y);
        sim.substrate
            .entities
            .health_mut_for_test(id)
            .unwrap()
            .set_for_test(rules.object(name).unwrap().strength);
        sim.remove_entity_occupancy(id);
        super::tests::stamp_type_foundation(&mut sim, &rules, id);
        sim.add_entity_occupancy(id);
        assert!(
            sim.register_live_object(id),
            "the supplied live building takes ordinary visits"
        );
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    Some((
        SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        },
        owner,
        2,
    ))
}

fn paid_infantry_with_backup() -> Option<(crate::sim::runtime::SimRuntime, InternedId, u64, u64)> {
    use crate::sim::world::{FrameEffects, TickLane};
    let (mut runtime, owner, barracks) = retail_barracks_sale_runtime(true, false, 50_000)?;
    for _ in 0..8 {
        runtime
            .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
    }
    for _ in 0..2 {
        assert!(
            enqueue_by_type(
                &mut runtime.simulation,
                &runtime.resources.rules,
                "Russians",
                "E2",
                &mut FrameEffects::default(),
                false,
            )
            .is_ok()
        );
    }
    for _ in 0..100 {
        if runtime.simulation.houses[&owner].economy().spent_credits() > 0 {
            break;
        }
        runtime
            .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
    }
    let sim = &runtime.simulation;
    let backup = sim
        .entities()
        .iter_sorted()
        .find(|(id, entity)| *id != barracks && sim.interner.resolve(entity.type_ref()) == "NAHAND")
        .map(|(id, _)| id)
        .unwrap();
    Some((runtime, owner, barracks, backup))
}

/// A real Temporal owner supplies the online transition, but not a queue
/// callback. Capture449284 supplies later automatic recovery. Save/load must
/// retain +71 so the otherwise identical user hold refuses that recovery.
#[test]
#[ignore = "slow; CI runs it"]
fn offline_backup_recovery_distinguishes_saved_system_and_user_holds() {
    use crate::sim::house_state::HouseState;
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::{FrameEffects, SnapshotProcessState};

    let mut hold_hashes = Vec::new();
    for user_hold in [false, true] {
        let Some((mut runtime, owner, barracks, backup)) = paid_infantry_with_backup() else {
            return;
        };
        let rules = &runtime.resources.rules;
        let sim = &mut runtime.simulation;
        let other = sim.interner.intern("Opponent");
        let mut house = HouseState::new(other, 1, Some(owner), false, 50_000, 10);
        house.project_country_mults(rules, &sim.interner);
        sim.houses.register(house);
        assert!(sim.houses.order().contains(&owner));
        let attacker = sim
            .spawn_object("CLEG", "Opponent", 12, 20, 0, rules)
            .unwrap();
        let captured = sim
            .spawn_object("NAHAND", "Opponent", 28, 20, 0, rules)
            .unwrap();
        if user_hold {
            assert!(super::suspend_production(
                &sim.interner,
                &mut sim.production,
                &sim.session,
                "Russians",
                ProductionCategory::Infantry
            ));
        }
        sim.temporal_initiate_warp(
            attacker,
            Some(backup),
            rules,
            None,
            &mut FrameEffects::default(),
        );
        assert!(!sim.entities().get(backup).unwrap().building_online());
        sim.techno_limbo_with_rules(barracks, rules);
        Simulation::temporal_let_go(
            &mut sim.substrate,
            &mut sim.houses,
            &mut sim.power_states,
            attacker,
            rules.ares_form(),
        );
        assert!(sim.entities().get(backup).unwrap().building_online());
        let held = sim
            .production
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .unwrap();
        assert!(
            !held.is_running(),
            "release alone supplies no native queue callback"
        );
        let product = held.object.unwrap().entity_id;
        let progress = held.progress;
        let order = held.construction_order();
        let credits = sim.houses[&owner].economy().credits();
        let spent = sim.houses[&owner].economy().spent_credits();

        // Match Scenario load's native reseed while retaining process RNG and
        // exercising the production save/restore owner, not raw native SAV.
        sim.scenario_rng = SimRng::new(0);
        hold_hashes.push(sim.state_hash());
        let bytes = GameSnapshot::save(sim, 0, rules.simulation_config_hash(), "offline-backup", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.map.resolved_terrain,
            &mut restored.map.shared_cell_dummy,
            SnapshotProcessState::Live(sim),
        );
        restored.restore_after_snapshot_load().unwrap();
        restored.resolve_type_handles(rules);
        restored.rebuild_caches_after_load(
            sim.map.resolved_terrain.as_ref().unwrap().clone(),
            sim.terrain_speed_config().clone(),
            rules,
        );
        assert!(restored.rebuild_dynamic_navigation(rules));
        assert_eq!(restored.state_hash(), sim.state_hash());

        for branch in [&mut *sim, &mut restored] {
            branch.change_owner_with_rules(
                captured,
                owner,
                rules,
                None,
                &mut FrameEffects::default(),
            );
            let factory = branch
                .production
                .factories()
                .view(owner, ProductionCategory::Infantry)
                .unwrap();
            assert_eq!(
                factory.is_running(),
                !user_hold,
                "only a system hold auto-recovers"
            );
            assert_eq!(factory.progress, progress);
            assert_eq!(factory.object.unwrap().entity_id, product);
            assert_eq!(factory.construction_order(), order);
            assert_eq!(factory.queue.len(), 1);
            assert_eq!(branch.houses[&owner].economy().credits(), credits);
            assert_eq!(branch.houses[&owner].economy().spent_credits(), spent);
            if user_hold {
                assert!(
                    enqueue_by_type(
                        branch,
                        rules,
                        "Russians",
                        "E2",
                        &mut FrameEffects::default(),
                        false
                    )
                    .is_ok()
                );
                let factory = branch
                    .production
                    .factories()
                    .view(owner, ProductionCategory::Infantry)
                    .unwrap();
                assert!(
                    factory.is_running(),
                    "ordinary same-type selection resumes the original head"
                );
                assert_eq!(factory.object.unwrap().entity_id, product);
                assert_eq!(factory.queue.len(), 1);
            }
        }
        assert_eq!(restored.state_hash(), sim.state_hash());
    }
    assert_ne!(
        hold_hashes[0], hold_hashes[1],
        "automatic-recovery eligibility is simulation state"
    );
}

/// Cancelling the active item while the only barracks sells: StartNext4CA5A0
/// pops one queued type and its forced Begin (4CA60A) refuses, so the
/// Factory keeps one queued type and no object. A save made then must load.
#[test]
fn restore_accepts_a_queued_tail_left_by_a_refused_start_next() {
    use crate::sim::world::{FrameEffects, TickLane};

    let Some((mut runtime, owner, barracks)) = retail_barracks_sale_runtime(false, true, 50_000)
    else {
        return;
    };
    for _ in 0..8 {
        runtime
            .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
    }
    for name in ["E2", "FLAKT", "FLAKT"] {
        assert!(
            enqueue_by_type(
                &mut runtime.simulation,
                &runtime.resources.rules,
                "Russians",
                name,
                &mut FrameEffects::default(),
                false
            )
            .is_ok()
        );
    }
    for _ in 0..100 {
        if runtime.simulation.houses[&owner].economy().spent_credits() > 0 {
            break;
        }
        runtime
            .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
    }
    let rules = &runtime.resources.rules;
    let sim = &mut runtime.simulation;
    assert!(super::production_sell::sell_back(
        sim,
        rules,
        barracks,
        super::SellOrder::Player,
        None,
        &mut FrameEffects::default()
    ));
    assert!(cancel_production_for_owner(
        sim,
        rules,
        "Russians",
        super::ProductionCancellation::Type {
            type_id: "E2".into(),
            naval: false
        },
        false,
        &mut FrameEffects::default(),
    ));
    let factory = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap();
    assert!(factory.object.is_none());
    assert_eq!(factory.queue.len(), 1);
    sim.validate_restored_factory_state(rules).unwrap();
}

/// Execute the callback boundary separately from sale crew/animation. The
/// native factory_loss sale controls use this same declared boundary so all
/// RNG streams and identity allocation can be compared without conflating
/// legitimate stage1 crew construction with a forbidden queued constructor.
#[test]
fn retail_barracks_sale_callbacks_reject_successor_or_keep_surviving_producer() {
    use crate::sim::world::{FrameEffects, TickLane, UninitContext};

    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/sidebar_oracle/factory_sale_queue.json",
    ))
    .unwrap();
    let rows = native["controls"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for row in rows {
        let successor = row["successor"].as_str().unwrap();
        let second_barracks = row["surviving_barracks"].as_bool().unwrap();
        let Some((mut runtime, owner, barracks)) =
            retail_barracks_sale_runtime(second_barracks, successor == "FLAKT", 50_000)
        else {
            return;
        };
        let wallet = row["initial"]["credits"].as_i64().unwrap() as i32
            + row["initial"]["spent"].as_i64().unwrap() as i32;
        runtime
            .simulation
            .houses
            .get_mut(&owner)
            .unwrap()
            .economy_mut()
            .set_credits_for_test(wallet);
        for _ in 0..8 {
            runtime
                .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
                .unwrap();
        }
        let successor_type = runtime.simulation.interner.get(successor).unwrap();
        let options = super::build_options_for_owner(
            &runtime.simulation,
            &runtime.resources.rules,
            "Russians",
        );
        assert!(
            options
                .iter()
                .any(|option| option.type_id == successor_type && option.enabled),
            "real prerequisites for {successor}"
        );
        for name in ["E2", successor] {
            assert!(
                enqueue_by_type(
                    &mut runtime.simulation,
                    &runtime.resources.rules,
                    "Russians",
                    name,
                    &mut FrameEffects::default(),
                    false
                )
                .is_ok()
            );
        }
        for _ in 0..100 {
            if runtime.simulation.houses[&owner].economy().spent_credits() > 0 {
                break;
            }
            runtime
                .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
                .unwrap();
        }
        let product = held_id(&runtime.simulation, owner, ProductionCategory::Infantry);
        let before = runtime
            .simulation
            .production
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .unwrap();
        let progress = before.progress;
        assert!(progress > 0 && progress < super::PRODUCTION_STEPS);
        let factory_order = before.construction_order();
        assert!(super::production_sell::sell_back(
            &mut runtime.simulation,
            &runtime.resources.rules,
            barracks,
            super::SellOrder::Player,
            None,
            &mut FrameEffects::default()
        ));
        let sim = &mut runtime.simulation;
        assert!(!sim.houses[&owner].tech_recheck_pending());
        let rng = (
            sim.main_rng.logical_state(),
            sim.scenario_rng.logical_state(),
            sim.mapgen_rng.logical_state(),
        );
        let identity = sim.next_stable_object_id();
        let credits = sim.houses[&owner].economy().credits();
        let paid = sim.houses[&owner].economy().spent_credits();
        let before_native = &row["after_selling"];
        let after_native = &row["after_limbo"];
        assert_eq!(
            i64::from(credits),
            before_native["credits"].as_i64().unwrap()
        );
        assert_eq!(i64::from(paid), before_native["spent"].as_i64().unwrap());
        assert_eq!(
            u64::from(progress),
            before_native["stage"].as_u64().unwrap()
        );
        assert_eq!(before_native["queue"], serde_json::json!([successor]));
        assert_eq!(row["constructor_count"], 0);
        assert_eq!(row["identity_delta"], 0);
        assert_eq!(row["rng"]["request_count"], 0);
        assert_eq!(row["rng"]["raw_advance_count"], 0);
        assert_eq!(row["rng"]["unchanged"], true);
        assert_eq!(row["rng"]["before_sha256"], row["rng"]["after_sha256"]);
        let mut context = UninitContext::new(&runtime.resources.rules);
        sim.techno_limbo_with_context(barracks, context.reborrow());
        assert_eq!(
            sim.next_stable_object_id(),
            identity,
            "{successor}: no StartNext constructor before admission"
        );
        assert_eq!(
            (
                sim.main_rng.logical_state(),
                sim.scenario_rng.logical_state(),
                sim.mapgen_rng.logical_state()
            ),
            rng,
            "callback boundary consumes no RNG: {successor}"
        );
        assert_eq!(
            i64::from(sim.houses[&owner].economy().credits()),
            after_native["credits"].as_i64().unwrap()
        );
        assert_eq!(
            i64::from(sim.houses[&owner].economy().spent_credits()),
            after_native["spent"].as_i64().unwrap()
        );
        assert_eq!(
            sim.entities().contains(product),
            !after_native["product_disposed"].as_bool().unwrap()
        );
        assert_eq!(
            sim.production
                .factories()
                .view(owner, ProductionCategory::Infantry)
                .is_some(),
            after_native["factory_present"].as_bool().unwrap()
        );
        if second_barracks {
            let factory = sim
                .production
                .factories()
                .view(owner, ProductionCategory::Infantry)
                .unwrap();
            assert_eq!(factory.construction_order(), factory_order);
            assert_eq!(factory.object.unwrap().entity_id, Some(product));
            assert_eq!(factory.queue.len(), 1);
            assert_eq!(sim.houses[&owner].economy().credits(), credits);
        } else {
            assert!(!sim.entities().contains(product));
            assert!(
                sim.production
                    .factories()
                    .view(owner, ProductionCategory::Infantry)
                    .is_none()
            );
            assert_eq!(sim.houses[&owner].economy().credits(), credits + paid);
        }
        // Repeated native BuildingLimbo still runs509140; no duplicate refund
        // or destruction, even though ObjectConceal itself is now a no-op.
        let after = (
            sim.houses[&owner].economy().credits(),
            sim.houses[&owner].economy().spent_credits(),
            sim.next_stable_object_id(),
        );
        sim.techno_limbo_with_context(barracks, context);
        assert_eq!(
            (
                sim.houses[&owner].economy().credits(),
                sim.houses[&owner].economy().spent_credits(),
                sim.next_stable_object_id()
            ),
            after,
            "repeated callback, {successor}"
        );
    }
}

/// Use physical stock Battle rules through the scenario reader, including its
/// mode/map passes, and the three original-byte controls documented in
/// tools/sidebar_oracle/factory_loss.md. The full bound runtime must preserve
/// Factory-before-House cancellation, wallet/statistics and held-object cleanup.
/// Healthy preplaced buildings are synthetic priors from `spawn_structure`,
/// with retail health/foundations applied. Removal reaches real UnInit/first
/// Limbo and the runtime; building admission/construction and map loading are
/// outside this fixture.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn retail_prerequisite_loss_refunds_after_the_factory_charge_sweep() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/sidebar_oracle/factory_loss.json",
    ))
    .expect("original factory-loss controls");
    for row in native["controls"].as_array().unwrap() {
        let loss = row["loss"].as_str().unwrap();
        let wallet = row["wallet"].as_i64().unwrap() as i32;
        let lost_building = match loss {
            "GATECH" => 4,
            "GAWEAP" => 1,
            other => panic!("unknown native loss {other}"),
        };
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        assert_eq!(
            rules.object("MGTK").unwrap().prerequisite,
            ["GAWEAP", "GATECH"].map(|name| crate::rules::prerequisite::Prerequisite::Building(
                rules.building_ids.iter().position(|id| id == name).unwrap() as i32,
            ))
        );
        assert!(rules.object("GATECH").unwrap().factory_type().is_none());
        let mut sim = Simulation::with_seed(0xfac7_1307);
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::test_flat_ground_grid(64),
        );
        intern_rule_type_ids(&mut sim.interner, rules);
        sim.resolve_type_handles(rules);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.set_input_delay_ticks(0);
        let owner = sim.interner.intern("Americans");
        sim.session.set_current_house_for_test(Some(owner));
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 50_000, 10,
            ));
        for (index, name) in ["GAWEAP", "GAPILE", "GACNST", "GATECH", "GAPOWR", "GAPOWR"]
            .into_iter()
            .enumerate()
        {
            let id = index as u64 + 1;
            spawn_structure(
                &mut sim,
                rules,
                id,
                "Americans",
                name,
                10 + index as u16 * 5,
                10,
            );
            sim.substrate
                .entities
                .health_mut_for_test(id)
                .unwrap()
                .set_for_test(rules.object(name).unwrap().strength);
            sim.remove_entity_occupancy(id);
            super::tests::stamp_type_foundation(&mut sim, rules, id);
            sim.add_entity_occupancy(id);
        }
        assert!(
            enqueue_by_type(
                &mut sim,
                rules,
                "Americans",
                "MGTK",
                &mut crate::sim::world::FrameEffects::default(),
                false,
            )
            .is_ok()
        );
        let held = held_id(&sim, owner, ProductionCategory::Vehicle);
        for _ in 0..1000 {
            sim.advance_tick(&[], Some(rules), None, None, 67);
            if sim
                .production
                .factories()
                .view(owner, ProductionCategory::Vehicle)
                .unwrap()
                .progress
                >= 1
            {
                break;
            }
        }
        let vehicle = sim
            .production
            .factories()
            .view(owner, ProductionCategory::Vehicle)
            .unwrap();
        assert_eq!(
            u64::from(vehicle.progress),
            row["before"]["factories"]["MGTK"]["stage"]
                .as_u64()
                .unwrap()
        );
        let balance = sim
            .production
            .factories_mut()
            .test_factory_mut(owner, ProductionCategory::Vehicle)
            .unwrap()
            .balance();
        assert_eq!(
            i64::from(balance),
            row["before"]["factories"]["MGTK"]["balance"]
                .as_i64()
                .unwrap()
        );
        assert!(
            enqueue_by_type(
                &mut sim,
                rules,
                "Americans",
                "E1",
                &mut crate::sim::world::FrameEffects::default(),
                false,
            )
            .is_ok()
        );
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .economy_mut()
            .set_credits_for_test(wallet);
        assert_eq!(
            i64::from(sim.houses[&owner].economy().spent_credits()),
            row["before"]["spent"].as_i64().unwrap()
        );
        assert_eq!(
            sim.houses[&owner].tech_recheck_pending(),
            row["before"]["dirty"].as_bool().unwrap()
        );
        let frame = sim.session.binary_frame() as i32;
        for category in [ProductionCategory::Vehicle, ProductionCategory::Infantry] {
            sim.production
                .factories_mut()
                .test_factory_mut(owner, category)
                .unwrap()
                .set_step_timer_for_test(crate::sim::timer::CdTimer::started(frame, 0));
        }
        // Native BuildingLimbo445D99 sets House+1FC for either loss, but
        // only a Factory= building reaches UpdateFactoryQueue445E14. The
        // prerequisite-only loss refunds at the local event tail, after all
        // factories tried to charge (Logic55B66A -> House4F92E2 -> 647260).
        sim.uninit_with_rules(lost_building, rules);
        assert_eq!(
            sim.houses[&owner].tech_recheck_pending(),
            row["after_removal"]["dirty"].as_bool().unwrap()
        );
        let mut resources = crate::sim::runtime::SimResources::empty();
        resources.rules = retail.rules;
        let mut runtime = crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(resources),
        };
        let mut output = runtime
            .advance_frame(
                &[],
                67,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("bound production loss frame");
        let admitted = output.take_admitted_commands();
        let event_kinds: Vec<_> = admitted
            .iter()
            .map(|command| {
                assert_eq!(command.execute_tick, output.tick.tick);
                let crate::sim::command::Command::SynchronizedRecord { record } = &command.payload
                else {
                    panic!("prerequisite-loss cancellation must retain its native record");
                };
                let event = crate::sim::command::ProductionRecord::decode(record).unwrap();
                assert_eq!((event.house_id, event.frame), (0, frame));
                assert_eq!(
                    event.type_index,
                    runtime
                        .resources
                        .rules
                        .type_array_index(
                            crate::rules::object_type::ObjectCategory::Vehicle,
                            "MGTK"
                        )
                        .unwrap()
                );
                u64::from(event.event.opcode())
            })
            .collect();
        assert_eq!(
            event_kinds,
            row["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_u64().unwrap())
                .collect::<Vec<_>>()
        );
        let crate::sim::runtime::SimRuntime {
            simulation: mut sim,
            resources: _,
        } = runtime;
        assert_gone(&sim, held, &[]);
        assert!(
            sim.production
                .factories()
                .view(owner, ProductionCategory::Vehicle)
                .is_none(),
            "native cancellation releases the empty factory and held Techno"
        );
        let expected = &row["after_events"];
        assert!(expected["factories"]["MGTK"].is_null());
        let infantry = sim
            .production
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .unwrap();
        assert_eq!(
            u64::from(infantry.progress),
            expected["factories"]["E1"]["stage"].as_u64().unwrap(),
            "{loss}/wallet{wallet}: a prerequisite refund cannot fund an earlier factory visit"
        );
        let balance = sim
            .production
            .factories_mut()
            .test_factory_mut(owner, ProductionCategory::Infantry)
            .unwrap()
            .balance();
        assert_eq!(
            i64::from(balance),
            expected["factories"]["E1"]["balance"].as_i64().unwrap()
        );
        assert_eq!(
            i64::from(sim.houses[&owner].economy().credits()),
            expected["credits"].as_i64().unwrap()
        );
        assert_eq!(
            i64::from(sim.houses[&owner].economy().spent_credits()),
            expected["spent"].as_i64().unwrap()
        );
        assert_eq!(
            sim.houses[&owner].tech_recheck_pending(),
            expected["dirty"].as_bool().unwrap()
        );
    }
}

// The save traces the snapshot layout once per process; unoptimized, that
// trace and this body's four simulations need more than libtest's 2 MiB.
#[test]
fn prerequisite_loss_events_preserve_player_copies_cleanup_and_snapshot_replay() {
    crate::test_fixture::on_game_stack(
        prerequisite_loss_events_preserve_player_copies_cleanup_and_snapshot_replay_body,
    );
}

fn prerequisite_loss_events_preserve_player_copies_cleanup_and_snapshot_replay_body() {
    use crate::sim::command::{CommandEnvelope, ProductionEvent};
    use crate::sim::replay::{ReplayHeader, ReplayLog, ReplayRunner};
    use crate::sim::runtime::{SimResources, SimRuntime};
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::{FrameEffects, TickLane};

    let (mut sim, rules, owner) = world(0xfac7_1308);
    sim.session.set_current_house_for_test(Some(owner));
    for name in ["SMIN", "SMIN", "MTNK"] {
        assert!(
            enqueue_by_type(
                &mut sim,
                &rules,
                "Americans",
                name,
                &mut FrameEffects::default(),
                false,
            )
            .is_ok()
        );
    }
    let parent = held_id(&sim, owner, ProductionCategory::Vehicle);
    let child_ids = children(&sim, parent);
    for _ in 0..40 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    assert!(!sim.houses[&owner].tech_recheck_pending());
    sim.uninit_with_rules(4, &rules);
    assert!(sim.houses[&owner].tech_recheck_pending());
    // Full native Scenario load reseeds its saved stream to zero. Isolate the
    // recheck roundtrip from that intentional transition, and retain the live
    // process cursors through the same in-scenario load seam as the app.
    sim.scenario_rng = SimRng::new(0);
    let bytes = GameSnapshot::save(&sim, 0, rules.simulation_config_hash(), "factory-loss", 0);
    let mut restored = GameSnapshot::load(&bytes).expect("current snapshot").sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.map.resolved_terrain,
        &mut restored.map.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    restored
        .restore_after_snapshot_load()
        .expect("restore held-object references");
    restored.resolve_type_handles(&rules);
    assert!(
        restored.houses[&owner].tech_recheck_pending(),
        "a saved loss cannot consume the pending recheck"
    );
    assert_eq!(restored.state_hash(), sim.state_hash(), "saved loss state");

    let header = ReplayHeader {
        version: crate::sim::replay::REPLAY_VERSION,
        tick_hz: 15,
        seed: sim.session.seed(),
        pixel_conversion_bounds: sim.session.pixel_conversion_bounds(),
        map_name: sim.session.map_name().to_owned(),
        rules_hash: rules.simulation_config_hash(),
    };
    let mut resources = SimResources::empty();
    resources.rules = rules;
    let mut live = SimRuntime {
        simulation: sim,
        resources: std::sync::Arc::new(resources),
    };
    let mut replay_resources = SimResources::empty();
    replay_resources.rules = manager_rules();
    let mut replay = SimRuntime {
        simulation: restored,
        resources: std::sync::Arc::new(replay_resources),
    };
    let type_id = live.simulation.interner.get("SMIN").unwrap();
    let cancellation = |event| {
        CommandEnvelope::synchronized(
            encode_production_record(
                &live.simulation.interner,
                &live.simulation.session,
                &live.simulation.houses,
                owner,
                event,
                type_id,
                &live.resources.rules,
            )
            .unwrap(),
            live.simulation.session.tick() + 1,
        )
    };
    let input = cancellation(ProductionEvent::Abandon);
    let abandon_all = cancellation(ProductionEvent::AbandonAll);
    let mut output = live
        .advance_frame(
            &[input.clone()],
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default(),
        )
        .expect("loss and player cancel frame");
    let admitted_commands = output.take_admitted_commands();
    assert_eq!(
        admitted_commands,
        [input.clone(), input, abandon_all],
        "the player's identical ABANDON and the strip's ABANDON both reach the event tail"
    );
    assert_eq!(output.tick.executed_commands, 3);
    assert_gone(&live.simulation, parent, &child_ids);
    // Phobos TechnoClass_Init (hook 0x6F42F7) sets House1FC again as the
    // abandons construct the next queued heads and their slaves.
    assert_eq!(
        live.simulation.houses[&owner].tech_recheck_pending(),
        crate::rules::PHOBOS_ENABLED
    );
    let head = held_id(&live.simulation, owner, ProductionCategory::Vehicle);
    assert_eq!(
        live.simulation.interner.resolve(
            live.simulation
                .substrate
                .entities
                .get(head)
                .unwrap()
                .type_ref()
        ),
        "MTNK"
    );
    assert!(
        live.simulation
            .production
            .factories()
            .view(owner, ProductionCategory::Vehicle)
            .unwrap()
            .queue
            .is_empty()
    );
    let mut log = ReplayLog::new(header);
    log.record_tick(output.tick.tick, admitted_commands, output.tick.state_hash);
    let hashes =
        ReplayRunner::run_runtime(&mut replay, &log, 67).expect("recorded production replay");
    assert_eq!(hashes, [Some(live.simulation.state_hash())]);
    assert_gone(&replay.simulation, parent, &child_ids);
    let mut next = live
        .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
        .expect("post-loss frame");
    assert!(
        next.take_admitted_commands().is_empty(),
        "the consumed dirty flag emits no repeated cancellation"
    );
}

use super::lifecycle_fixture::children;

fn assert_gone(sim: &Simulation, parent: u64, child_ids: &[u64]) {
    assert!(!sim.substrate.entities.contains(parent));
    for &child in child_ids {
        assert!(!sim.substrate.entities.contains(child));
    }
}

/// A 900-credit tank buildable from a war factory, and an Industrial Plant type
/// (`UnitsCostBonus=.75`) that is not yet on the map, for a house with no money.
fn plant_world() -> (Simulation, RuleSet, InternedId) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=HTNK\n\
         [BuildingTypes]\n0=NAWEAP\n1=NAINDP\n\
         [HTNK]\nOwner=Russians\nCost=900\nStrength=400\nSpeed=5\nTechLevel=1\n\
         [NAWEAP]\nOwner=Russians\nFactory=UnitType\n\
         [NAINDP]\nStrength=1000\nFoundation=1x1\nFactoryPlant=yes\nUnitsCostBonus=.75\n",
    ))
    .expect("FactoryPlant fixture");
    let mut sim = Simulation::with_seed(0xc057_0f01);
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        32,
    ));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("Russians");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    spawn_structure(&mut sim, &rules, 1, "Russians", "NAWEAP", 10, 10);
    (sim, rules, owner)
}

fn spawn_plant(sim: &mut Simulation, rules: &RuleSet) {
    sim.spawn_object("NAINDP", "Russians", 20, 20, 0, rules)
        .expect("the Industrial Plant unlimbos");
}

/// With no money the tank still starts (`HouseClass::CanBuild @ 0x004F7870` has no
/// money check) owing its house's Cost_Of (`0x004C9DE1`), which a live Industrial
/// Plant discounts, and the sidebar offers it at that price, not greyed.
#[test]
fn a_build_starts_without_money_owing_its_cost_of() {
    let (mut sim, rules, owner) = plant_world();
    spawn_plant(&mut sim, &rules);
    let options = super::build_options_for_owner(&sim, &rules, "Russians");
    let tank = options
        .iter()
        .find(|option| sim.interner.resolve(option.type_id) == "HTNK")
        .expect("the tank is offered");
    assert!(tank.enabled);
    assert_eq!(tank.cost, 675);
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Russians",
            "HTNK",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    for _ in 0..30 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    let factory = sim
        .production
        .factories_mut()
        .test_factory_mut(owner, ProductionCategory::Vehicle)
        .unwrap();
    assert_eq!(factory.balance(), 675);
    assert!(factory.on_hold() && factory.progress() == 0);
}

/// The cancel refund is the Cost_Of at cancel time less the Balance still owed
/// (`0x004CA029..0x004CA046`). An Industrial Plant built after the first step
/// lowers the Cost_Of below that Balance, so the cancel takes money.
#[test]
fn a_cancel_refunds_the_cost_of_at_cancel_time() {
    let (mut sim, rules, owner) = plant_world();
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Russians",
            "HTNK",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    crate::sim::credit_income::add_credits(&mut sim.houses, owner, 1000);
    let progress = |sim: &mut Simulation| {
        let factory = sim
            .production
            .factories_mut()
            .test_factory_mut(owner, ProductionCategory::Vehicle)
            .unwrap();
        (factory.progress(), factory.balance())
    };
    for _ in 0..2000 {
        if progress(&mut sim).0 > 0 {
            break;
        }
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    // The first step pays 900 / 53.
    assert_eq!(progress(&mut sim), (1, 884));
    spawn_plant(&mut sim, &rules);
    let before = sim.houses[&owner].economy().credits();
    assert!(cancel_production_for_owner(
        &mut sim,
        &rules,
        "Russians",
        crate::sim::production::ProductionCancellation::Type {
            type_id: "HTNK".into(),
            naval: false
        },
        false,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert_eq!(sim.houses[&owner].economy().credits(), before + 675 - 884);
}

/// Bounded production loop: the declared lab's startup pool has one infantry,
/// so its fallback grants an otherwise unbuildable type without an override.
/// Existing owners perform capture, payment, save restoration and loss ABANDON.
#[test]
fn secret_lab_fallback_capture_paid_queue_snapshot_and_loss_share_the_existing_owners() {
    use crate::sim::house_state::HouseState;
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::world::{FrameEffects, SnapshotProcessState};

    let mut ini = manager_ini();
    ini.merge(&IniFile::from_str(
        "[BuildingTypes]\n7=LAB\n\
        [LAB]\nStrength=100\nCapturable=yes\nNeedsEngineer=yes\nSecretLab=yes\n\
        [General]\nSecretInfantry=E1\n[E1]\nTechLevel=-1\n[Clear]\nBuildable=yes\n",
    ));
    let (mut sim, rules, owner) = world_with(RuleSet::from_ini(&ini).unwrap(), 0x68c0_5001);
    sim.session.set_current_house_for_test(Some(owner));
    let other = sim.interner.intern("Russians");
    sim.houses
        .register(HouseState::new(other, 1, Some(other), false, 0, 10));
    // Ordinary building Unlimbo needs buildable Clear and a cell inside
    // the supplied Size diamond. This also publishes its native threat cache.
    super::tests::install_infantry_delivery_fixture_map(&mut sim);
    let lab = sim
        .spawn_object("LAB", "Russians", 30, 20, 0, &rules)
        .unwrap();
    Simulation::assign_secret_lab_production(
        &mut sim.interner,
        &mut sim.scenario_rng,
        &mut sim.substrate,
        &rules,
    );
    let fallback = sim
        .substrate
        .entities
        .get(lab)
        .unwrap()
        .secret_lab_fallback()
        .unwrap();
    assert_eq!(sim.interner.resolve(fallback.1), "E1");
    // Native Begin_Production takes already-admitted events and checks the
    // build limit, so the pre-capture gate belongs to the sidebar/Select owner.
    assert!(
        !super::production_tech::build_option_for_owner(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &sim.ext_modules,
            &rules,
            sim.interner.get("Americans"),
            "E1"
        )
        .unwrap()
        .enabled
    );
    sim.change_owner_with_rules(lab, owner, &rules, None, &mut FrameEffects::default());
    assert!(
        super::production_tech::build_option_for_owner(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            &sim.ext_modules,
            &rules,
            sim.interner.get("Americans"),
            "E1"
        )
        .unwrap()
        .enabled
    );
    assert_eq!(sim.houses[&owner].base_projection().secret_labs(), [lab]);
    assert!(
        sim.houses[&other]
            .base_projection()
            .secret_labs()
            .is_empty()
    );
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut FrameEffects::default(),
            false
        )
        .is_ok()
    );
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut FrameEffects::default(),
            false
        )
        .is_ok()
    );
    let product = held_id(&sim, owner, ProductionCategory::Infantry);
    for _ in 0..20 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    assert_eq!(held_id(&sim, owner, ProductionCategory::Infantry), product);
    let progress = sim
        .production
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap()
        .progress;
    assert!(
        progress > 0 && progress < 54,
        "actual paid work: {progress}"
    );
    assert!(sim.houses[&owner].economy().spent_credits() > 0);
    let bytes = GameSnapshot::save(&sim, 0, rules.simulation_config_hash(), "secret-lab", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.map.resolved_terrain,
        &mut restored.map.shared_cell_dummy,
        SnapshotProcessState::Live(&sim),
    );
    restored.restore_after_snapshot_load().unwrap();
    restored.resolve_type_handles(&rules);
    assert_eq!(
        restored
            .substrate
            .entities
            .get(lab)
            .unwrap()
            .secret_lab_fallback(),
        Some(fallback)
    );
    assert_eq!(
        restored.houses[&owner].base_projection().secret_labs(),
        [lab]
    );
    assert_eq!(
        held_id(&restored, owner, ProductionCategory::Infantry),
        product
    );
    assert!(
        super::production_tech::build_option_for_owner(
            &restored.substrate.entities,
            &restored.interner,
            &restored.type_tech_levels,
            &restored.production,
            &restored.session,
            &restored.debug_tools,
            &restored.houses,
            &restored.trigger_runtime,
            &restored.ext_modules,
            &rules,
            restored.interner.get("Americans"),
            "E1"
        )
        .unwrap()
        .enabled
    );
    let credits = restored.houses[&owner].economy().credits();
    let spent = restored.houses[&owner].economy().spent_credits();
    restored.change_owner_with_rules(lab, other, &rules, None, &mut FrameEffects::default());
    assert!(
        restored.houses[&owner]
            .base_projection()
            .secret_labs()
            .is_empty()
    );
    assert_eq!(
        restored.houses[&other].base_projection().secret_labs(),
        [lab]
    );
    assert_eq!(
        restored
            .substrate
            .entities
            .get(lab)
            .unwrap()
            .secret_lab_fallback(),
        Some(fallback)
    );
    assert!(
        !super::production_tech::build_option_for_owner(
            &restored.substrate.entities,
            &restored.interner,
            &restored.type_tech_levels,
            &restored.production,
            &restored.session,
            &restored.debug_tools,
            &restored.houses,
            &restored.trigger_runtime,
            &restored.ext_modules,
            &rules,
            restored.interner.get("Americans"),
            "E1"
        )
        .unwrap()
        .enabled
    );
    // The loss recheck reaches ordinary strip cancellation. Both duplicate
    // requests are removed and the held identity is destroyed, not delivered.
    for _ in 0..2 {
        restored.advance_tick(&[], Some(&rules), None, None, 67);
    }
    assert!(!restored.substrate.entities.contains(product));
    assert!(
        restored
            .production
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .is_none()
    );
    assert!(restored.houses[&owner].economy().credits() >= credits);
    assert!(restored.houses[&owner].economy().spent_credits() >= spent);
    assert_eq!(restored.houses[&owner].economy().credits(), 50_000);
    restored.uninit_with_rules(lab, &rules);
    assert!(
        restored.houses[&other]
            .base_projection()
            .secret_labs()
            .is_empty()
    );
}

/// The structure rewrite is in the shared `House::Abandon_Production` body.
/// A single cancel with the held type's index and a nonzero BuildCat — the
/// shape a factory building's detach passes — removes one queued copy and
/// leaves the held product. Without the queue option the same selector keeps
/// vanilla's queue and abandons the held build.
#[test]
fn a_single_structure_cancel_removes_a_queued_copy_before_the_held_product() {
    let mut ini = manager_ini();
    ini.merge(&IniFile::from_str(
        "[General]\nBuildingProductionQueue=yes\n",
    ));
    let rules = RuleSet::from_ini(&ini).expect("building queue fixture");
    let (mut sim, rules, owner) = world_with(rules, 71);
    let mut effects = crate::sim::world::FrameEffects::default();
    for _ in 0..2 {
        assert!(
            enqueue_by_type(&mut sim, &rules, "Americans", "GAPOWR", &mut effects, false).is_ok()
        );
    }
    assert_eq!(
        sim.production
            .factories()
            .view(owner, ProductionCategory::Building)
            .unwrap()
            .queue
            .len(),
        1,
        "the second structure waits behind the held one"
    );
    assert!(cancel_production_for_owner(
        &mut sim,
        &rules,
        "Americans",
        crate::sim::production::ProductionCancellation::Type {
            type_id: "GAPOWR".into(),
            naval: false
        },
        false,
        &mut effects,
    ));
    assert!(
        sim.production
            .factories()
            .view(owner, ProductionCategory::Building)
            .unwrap()
            .queue
            .is_empty(),
        "the queued copy goes"
    );
    assert!(
        sim.production
            .factories()
            .view(owner, ProductionCategory::Building)
            .unwrap()
            .object
            .is_some(),
        "the held product stays"
    );
}

fn battle_lab_orders(names: &[&str]) -> Option<(Simulation, RuleSet, InternedId)> {
    let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
    let (mut sim, rules, owner) = world_with(rules, 828);
    sim.session.set_current_house_for_test(Some(owner));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.set_input_delay_ticks(0);
    for &name in names {
        enqueue_by_type(
            &mut sim,
            &rules,
            owner,
            name,
            &mut Default::default(),
            false,
        )
        .unwrap();
    }
    // The client already received these links at the end of the prior frame.
    sim.take_lifecycle_outputs_for_test();
    Some((sim, rules, owner))
}

fn cancellation_order<'a>(
    rules: &'a RuleSet,
    admitted: &[crate::sim::command::CommandEnvelope],
) -> Vec<(crate::sim::command::ProductionEvent, &'a str)> {
    use crate::sim::command::{Command, ProductionRecord};
    admitted
        .iter()
        .map(|cmd| {
            let Command::SynchronizedRecord { record } = &cmd.payload else {
                panic!("expected a production record")
            };
            let event = ProductionRecord::decode(record).unwrap();
            let selection = super::ProductionSelection {
                rtti: event.rtti,
                type_index: event.type_index,
                naval: event.naval != 0,
            };
            (
                event.event,
                selection.object_type(rules).unwrap().id.as_str(),
            )
        })
        .collect()
}

#[test]
fn battle_lab_loss_rejects_the_earlier_button_before_the_active_order() {
    use crate::sim::command::ProductionEvent::{Abandon, AbandonAll};
    use crate::sim::world::{FrameEffects, TickLane};
    for (category, first, second, kept) in [
        (ProductionCategory::Vehicle, "SREF", "MGTK", "FV"),
        (ProductionCategory::Infantry, "SPY", "CLEG", "E1"),
    ] {
        let Some((mut sim, rules, owner)) = battle_lab_orders(&[second, first, kept]) else {
            return;
        };
        sim.uninit_with_rules(4, &rules);
        let next = sim.next_stable_object_id();
        let mut output = sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        assert_eq!(
            cancellation_order(&rules, &output.take_admitted_commands()),
            [(AbandonAll, first), (Abandon, second), (AbandonAll, second)]
        );
        let successor = held_id(&sim, owner, category);
        assert_eq!(
            successor, next,
            "only the surviving type should be constructed"
        );
        assert_eq!(
            sim.interner
                .resolve(sim.entities().get(successor).unwrap().type_ref()),
            kept
        );
    }
}

fn mirage_sidebar(sim: &Simulation, owner: InternedId) -> super::ProductionSidebar {
    let category = ProductionCategory::Vehicle;
    let order =
        ["FV", "SREF", "MGTK"].map(|name| category.build_type(sim.interner.get(name).unwrap()));
    let link = super::ProductionFactoryVisit {
        category,
        type_id: order[2].id,
        construction_order: sim
            .production
            .factories()
            .view(owner, category)
            .unwrap()
            .construction_order(),
    };
    super::ProductionSidebar {
        owner,
        order: order.into(),
        links: vec![link],
    }
}

#[test]
fn battle_lab_loss_uses_retained_order_and_live_links_even_without_a_queued_copy() {
    use crate::sim::command::ProductionEvent::{Abandon, AbandonAll};
    use crate::sim::world::FrameEffects;
    let Some((mut sim, rules, owner)) = battle_lab_orders(&["MGTK"]) else {
        return;
    };
    assert!(sim.suspend_production_for_test("Americans", ProductionCategory::Vehicle));
    let mut strip = mirage_sidebar(&sim, owner);
    sim.uninit_with_rules(4, &rules);
    let check = |strip: &super::ProductionSidebar| {
        let mut effects = FrameEffects::default().with_production_sidebar(Some(strip));
        let events = sim
            .clone()
            .recheck_house_tech_tree(owner, &rules, &mut effects.reborrow());
        cancellation_order(&rules, &events)
    };
    // A saved order can differ from a fresh insertion. No Prism was queued.
    std::sync::Arc::make_mut(&mut strip.order).swap(1, 2);
    assert_eq!(
        check(&strip),
        [
            (Abandon, "MGTK"),
            (AbandonAll, "MGTK"),
            (AbandonAll, "SREF")
        ]
    );
    std::sync::Arc::make_mut(&mut strip.order).swap(1, 2);
    strip.links[0].construction_order += 1;
    assert_eq!(check(&strip), [(AbandonAll, "SREF"), (AbandonAll, "MGTK")]);
    strip.links.clear();
    assert_eq!(check(&strip), [(AbandonAll, "SREF"), (AbandonAll, "MGTK")]);
    strip.order = [strip.order[0]].into();
    assert!(check(&strip).is_empty());
}

#[test]
fn battle_lab_loss_uses_a_factory_link_changed_during_the_frame() {
    use crate::sim::command::ProductionEvent::{Abandon, AbandonAll};
    use crate::sim::world::FrameEffects;
    let Some((mut sim, rules, owner)) = battle_lab_orders(&["MGTK", "SREF", "FV"]) else {
        return;
    };
    let strip = mirage_sidebar(&sim, owner);
    let category = ProductionCategory::Vehicle;
    let mut effects = FrameEffects::default().with_production_sidebar(Some(&strip));
    assert!(cancel_production_for_owner(
        &mut sim,
        &rules,
        owner,
        super::ProductionCancellation::Category(category),
        false,
        &mut effects
    ));
    let active = sim.production.factories().view(owner, category).unwrap();
    assert_eq!(
        active.construction_order(),
        strip.links[0].construction_order
    );
    assert_eq!(active.object.unwrap().type_id, strip.order[1].id);
    sim.uninit_with_rules(4, &rules);
    let events = sim.recheck_house_tech_tree(owner, &rules, &mut effects);
    assert_eq!(
        cancellation_order(&rules, &events),
        [
            (Abandon, "SREF"),
            (AbandonAll, "SREF"),
            (AbandonAll, "MGTK")
        ]
    );
}

#[test]
fn a_full_aircraft_count_blocks_fresh_orders_but_keeps_an_accepted_one() {
    use crate::map::entities::EntityCategory;
    use crate::sim::command::CommandRefusal;
    use crate::sim::world::FrameEffects;

    let mut ini = manager_ini();
    ini.merge(&IniFile::from_str(
        "[General]\nPadAircraft=ORCA\n[ORCA]\nAirportBound=yes\n\
         [GAAIRC]\nStrength=1000\nNumberOfDocks=4\n[Clear]\nBuildable=yes\n",
    ));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 316);
    let owner = sim.intern("Americans");
    let jet = sim.intern("ORCA");
    let category = ProductionCategory::Aircraft;
    sim.spawn_object("GAAIRC", owner, 10, 14, 0, &rules)
        .unwrap();
    let set_airborne = |sim: &mut Simulation, count| {
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .tracking_mut_for_test()
            .set_active_for_test(EntityCategory::Aircraft, jet, count);
    };
    let order = |sim: &mut Simulation| {
        enqueue_by_type(sim, &rules, owner, jet, &mut FrameEffects::default(), false)
    };
    set_airborne(&mut sim, 4);
    assert_eq!(order(&mut sim), Err(CommandRefusal::QueueFull));
    set_airborne(&mut sim, 2);
    order(&mut sim).unwrap();
    order(&mut sim).unwrap();
    assert_eq!(order(&mut sim), Err(CommandRefusal::QueueFull));
    set_airborne(&mut sim, 4);
    let cancelled = held_id(&sim, owner, category);
    assert!(cancel_production_for_owner(
        &mut sim,
        &rules,
        owner,
        super::ProductionCancellation::Category(category),
        false,
        &mut FrameEffects::default()
    ));
    let next = sim.production.factories().view(owner, category).unwrap();
    assert_ne!(held_id(&sim, owner, category), cancelled);
    assert!(!sim.entities().contains(cancelled));
    assert!(next.is_running());
    assert_eq!(next.object.unwrap().type_id, jet);
    assert!(next.queue.is_empty());
}
