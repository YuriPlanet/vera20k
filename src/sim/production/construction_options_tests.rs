//! Original Building4456D0 attempts, joined to the existing admission owner.
//! Native pause/resume produces the supplied online input; the connected app
//! capture separately exercises the Temporal trigger and release.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::sim::house_state::HouseState;
use crate::sim::rng::trace_draws;
use crate::sim::temporal::TemporalState;
use crate::sim::world::intern_rule_type_ids;
use std::fmt::Write;

/// One Allied yard, a type with a prerequisite, and a type at `BuildLimit=1`.
fn draw_state_world() -> (Simulation, RuleSet, InternedId, u64) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=C0\n[C0]\nSide=GDI\n\
         [BuildingTypes]\n0=Yard\n1=Limit\n2=Req\n3=Needs\n4=Plain\n\
         [Yard]\nStrength=1000\nTechLevel=-1\nFactory=BuildingType\nOwner=C0\n\
         [Limit]\nStrength=100\nTechLevel=1\nBuildLimit=1\nOwner=C0\n\
         [Req]\nStrength=100\nTechLevel=1\nOwner=C0\n\
         [Needs]\nStrength=100\nTechLevel=1\nPrerequisite=Req\nOwner=C0\n\
         [Plain]\nStrength=100\nTechLevel=1\nOwner=C0\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let country = sim.interner.intern("C0");
    let owner = sim.interner.intern("H");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), true, 1000, 10));
    sim.session.set_current_house_for_test(Some(owner));
    let yard = sim.spawn_object("Yard", "H", 8, 8, 0, &rules).unwrap();
    (sim, rules, owner, yard)
}

/// `StripClass::Draw`'s two queries are the drawn result; `Recalculate`'s
/// retention test is a separate pass and a separate answer.
#[test]
fn cameo_draw_state_darkens_where_draw_does_not_decide_retention() {
    let (mut sim, rules, owner, yard) = draw_state_world();
    let needs = rules.object("Needs").unwrap();
    let limit = rules.object("Limit").unwrap();
    let plain = rules.object("Plain").unwrap();

    // A missing `Prerequisite=` is Recalculate's refusal, not Draw's darkening:
    // the entry keeps its brightness until the membership pass drops it.
    assert_eq!(
        strip_refusal(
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
            owner,
            needs
        ),
        Some(BuildDisabledReason::CannotBuild)
    );
    assert!(cameo_draw_state(&sim, &rules, owner, needs).enabled);

    assert!(cameo_draw_state(&sim, &rules, owner, limit).enabled);
    assert!(cameo_draw_state(&sim, &rules, owner, plain).enabled);

    // An offline factory keeps the entry and darkens it: Draw's
    // `FindFactory(1, 1, 1)` requires `+660`, `Recalculate`'s does not.
    let (entity, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(yard)
        .unwrap();
    entity.set_temporal_for_test(status, TemporalState::warped_by_for_test(yard));
    assert!(!sim.entities().get(yard).unwrap().building_online());
    assert!(
        strip_refusal(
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
            owner,
            plain
        )
        .is_none()
    );
    let offline = cameo_draw_state(&sim, &rules, owner, plain);
    assert!(!offline.enabled);
    // Ares hook 0x50B370 (10024F80) also answers at-limit without a usable
    // factory.
    assert_eq!(offline.at_build_limit, rules.ares_form());
    // The same live query clears the overlay when the yard is back online.
    let (entity, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(yard)
        .unwrap();
    entity.set_temporal_for_test(status, TemporalState::default());
    assert!(cameo_draw_state(&sim, &rules, owner, plain).enabled);

    // `BuildLimit=1` reached: still retained, drawn dark, and the press gate
    // reports the limit independently.
    sim.spawn_object("Limit", "H", 20, 8, 0, &rules).unwrap();
    assert!(
        strip_refusal(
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
            owner,
            limit
        )
        .is_none()
    );
    let at_limit = cameo_draw_state(&sim, &rules, owner, limit);
    assert!(!at_limit.enabled);
    assert!(at_limit.at_build_limit);
    // The ready-factory query asks the limit itself (`CanBuild(type, 1, 1)`),
    // so its null answer comes first; both arms draw the same overlay.
    let factories = FactoryRoster::of(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        &rules,
        owner,
    );
    assert_eq!(
        sidebar_state(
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
            owner,
            factories.as_ref(),
            limit
        ),
        Some(BuildDisabledReason::NoReadyFactory)
    );
}

/// The sidebar's batch asks every type's FindFactory of one roster of the
/// house's factories. Each answer is the one the type gets when asked alone,
/// with the yard online and with it offline.
#[test]
fn every_build_option_is_the_one_its_type_gets_alone() {
    let (mut sim, rules, owner, yard) = draw_state_world();
    for offline in [false, true] {
        if offline {
            let (entity, status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(yard)
                .unwrap();
            entity.set_temporal_for_test(status, TemporalState::warped_by_for_test(yard));
        }
        let batch = all_build_options_for_owner(&sim, &rules, "H");
        for id in &rules.building_ids {
            let alone = build_option_for_owner(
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
                Some(owner),
                id,
            )
            .unwrap();
            assert!(batch.contains(&alone), "{id} offline={offline}: {alone:?}");
        }
        let plain = sim.interner.get("Plain").unwrap();
        let plain = batch.iter().find(|option| option.type_id == plain).unwrap();
        assert_eq!(plain.enabled, !offline);
    }
}

#[test]
fn house_pass_carries_stored_building_order_before_recalculation() {
    // House4F9280 scans House+6C; startup684C58 instead scans the global
    // constructor array. Returning an earlier building to a house makes the
    // two orders differ and exercises the actual House lifecycle handoff.
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=C0\n[C0]\nSide=GDI\n\
         [BuildingTypes]\n0=InfFactory\n1=BuildFactory\n2=Build\n\
         [InfantryTypes]\n0=Inf\n\
         [InfFactory]\nStrength=1000\nTechLevel=-1\nFactory=InfantryType\nOwner=C0\n\
         [BuildFactory]\nStrength=1000\nTechLevel=-1\nFactory=BuildingType\nOwner=C0\n\
         [Build]\nStrength=100\nTechLevel=1\nOwner=C0\n\
         [Inf]\nStrength=100\nTechLevel=1\nOwner=C0\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let country = sim.interner.intern("C0");
    let owner = sim.interner.intern("H");
    let other = sim.interner.intern("Other");
    for id in [owner, other] {
        sim.houses
            .register(HouseState::new(id, 0, Some(country), true, 1000, 10));
    }
    sim.session.set_current_house_for_test(Some(owner));
    let earlier = sim
        .spawn_object("InfFactory", "H", 8, 8, 0, &rules)
        .unwrap();
    let later = sim
        .spawn_object("BuildFactory", "H", 12, 12, 0, &rules)
        .unwrap();
    for id in [earlier, later] {
        sim.discover_techno_for_test(id, owner, crate::sim::world::UninitContext::new(&rules));
    }
    sim.change_owner_with_rules(earlier, other, &rules, None, &mut Default::default());
    sim.change_owner_with_rules(earlier, owner, &rules, None, &mut Default::default());
    let inf = BuildTypeId::new(sim.interner.get("Inf").unwrap(), ObjectCategory::Infantry);
    let build = BuildTypeId::new(sim.interner.get("Build").unwrap(), ObjectCategory::Building);
    assert_eq!(initial_construction_options(&sim, &rules), [inf, build]);
    assert_eq!(
        construction_options_for_owner(&sim, &rules, owner),
        [build, inf]
    );
    let result = sim
        .advance_app_frame(
            &[],
            &rules,
            22,
            crate::sim::world::TickLane::Ordinary,
            &mut Default::default(),
        )
        .unwrap();
    let reached: Vec<_> = result
        .lifecycle_outputs
        .iter()
        .filter_map(|output| match *output {
            crate::sim::world::LifecycleOutput::SidebarConstructionOption {
                owner: reached,
                type_id,
            } if reached == owner => Some(Some(type_id)),
            crate::sim::world::LifecycleOutput::SidebarRecalculated { owner: reached }
                if reached == owner =>
            {
                Some(None)
            }
            _ => None,
        })
        .collect();
    assert_eq!(reached, [Some(build), Some(inf), None]);
}

#[test]
fn construction_options_match_original_gates_type_order_limit_and_warp_grant() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let native = crate::test_fixture::json("tools/can_build_construction_options.json");
        assert_eq!(native["rows"].as_array().unwrap().len(), 13);
        let families = [
            ("building", "BuildingTypes"),
            ("unit", "VehicleTypes"),
            ("infantry", "InfantryTypes"),
            ("aircraft", "AircraftTypes"),
        ];
        for row in native["rows"].as_array().unwrap() {
            // The rows are stock gamemd. Ares's outer CanBuild (Ares.dll
            // 0x10021BA1) also asks the factory finder, which refuses this row's
            // Naval=yes unit at its land factory.
            if ares_way && row["name"] == "unit uses its registry order" {
                continue;
            }
            let mut text = String::from("[Countries]\n0=C0\n[C0]\nSide=GDI\n");
            let factory_kind = match row["factory_rtti"].as_i64().unwrap() {
                7 => "BuildingType",
                40 => "UnitType",
                16 => "InfantryType",
                3 => "AircraftType",
                _ => "None",
            };
            writeln!(text, "[Factory]\nFactory={factory_kind}\nStrength=1000\nTechLevel=-1\nOwner=C0\n[Lab]\nStrength=1000\nTechLevel=-1\nSecretLab=yes").unwrap();
            for (family, section) in families {
                writeln!(text, "[{section}]").unwrap();
                if family == "building" {
                    writeln!(text, "900=Factory\n901=Lab").unwrap();
                }
                let Some(catalog) = row["catalogs"][family].as_array() else {
                    continue;
                };
                for (index, spec) in catalog.iter().enumerate() {
                    writeln!(text, "{index}={}", spec["id"].as_str().unwrap()).unwrap();
                }
                for spec in catalog {
                    writeln!(
                        text,
                        "[{}]\nStrength=100\nTechLevel={}\nBuildLimit={}\nNaval={}\nOwner=C0",
                        spec["id"].as_str().unwrap(),
                        spec["tech"].as_i64().unwrap_or(1),
                        spec["limit"].as_i64().unwrap_or(i32::MAX as i64),
                        if spec["naval"].as_bool().unwrap_or(false) {
                            "yes"
                        } else {
                            "no"
                        }
                    )
                    .unwrap();
                }
            }
            let mut ini = IniFile::from_str("[Clear]\nBuildable=yes\n");
            ini.merge(&IniFile::from_str(&text));
            let rules = RuleSet::from_ini(&ini).unwrap();
            let mut sim = Simulation::new();
            intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
            let country = sim.interner.intern("C0");
            let owner = sim.interner.intern("H");
            let other = sim.interner.intern("Other");
            for (id, human) in [(owner, true), (other, false)] {
                sim.houses
                    .register(HouseState::new(id, 0, Some(country), human, 1000, 10));
            }
            sim.session.set_current_house_for_test(Some(owner));
            let factory_owner = if row["owner"] == "other" {
                "Other"
            } else {
                "H"
            };
            let factory = sim
                .spawn_object("Factory", factory_owner, 8, 8, 0, &rules)
                .unwrap();
            let lab = sim.spawn_object("Lab", "Other", 12, 12, 0, &rules).unwrap();
            for (family, _) in families {
                for spec in row["catalogs"][family].as_array().into_iter().flatten() {
                    for n in 0..spec["owned"].as_u64().unwrap_or(0) {
                        sim.spawn_object(
                            spec["id"].as_str().unwrap(),
                            "H",
                            20 + n as u16,
                            20,
                            0,
                            &rules,
                        )
                        .unwrap();
                    }
                }
            }
            if row["limbo"].as_bool() == Some(true) {
                sim.techno_limbo_with_rules(factory, &rules);
            }
            sim.substrate
                .entities
                .get_mut(factory)
                .unwrap()
                .seldom
                .discovery
                .set_discovered_by_current_house_for_test(
                    row["discovered"].as_bool().unwrap_or(true),
                );
            for phase in row["results"].as_array().unwrap() {
                let (entity, status) = sim
                    .substrate
                    .entities
                    .get_mut_with_status_for_test(factory)
                    .unwrap();
                entity.set_temporal_for_test(
                    status,
                    if phase["online"].as_bool().unwrap() {
                        TemporalState::default()
                    } else {
                        TemporalState::warped_by_for_test(factory)
                    },
                );
                if let Some(grant) = phase["grant"].as_str() {
                    let id = sim.interner.get(grant).unwrap();
                    sim.substrate
                        .entities
                        .get_mut(lab)
                        .unwrap()
                        .assign_secret_lab_fallback((ObjectCategory::Infantry, id));
                    sim.change_owner_with_rules(lab, owner, &rules, None, &mut Default::default());
                }
                let label = format!("{} / {}", row["name"], phase["name"]);
                for call in phase["can_build"].as_array().unwrap() {
                    let object = rules
                        .object(call["type_id"].as_str().unwrap())
                        .unwrap_or_else(|| panic!("{label}: missing {}", call["type_id"]));
                    let answer = can_build(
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
                        owner,
                        object,
                        false,
                        true,
                    );
                    let expected = match call["answer"].as_i64().unwrap() {
                        1 => CanBuild::Yes,
                        -1 => CanBuild::AtLimit,
                        0 => CanBuild::No,
                        value => panic!("unknown native CanBuild {value}"),
                    };
                    assert_eq!(answer, expected, "{label}: {}", call["type_id"]);
                }
                let mut attempts = Vec::new();
                let (_, draws) = trace_draws(|| {
                    append_construction_options(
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
                        factory,
                        &mut attempts,
                    )
                });
                let actual: Vec<_> = attempts
                    .iter()
                    .map(|id| sim.interner.resolve(id.id))
                    .collect();
                let expected: Vec<_> = phase["attempted_additions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|entry| entry["type_id"].as_str().unwrap())
                    .collect();
                assert_eq!(actual, expected, "{label}");
                assert!(draws.is_empty(), "{label}: admission spends no RNG");
                assert_eq!(
                    row["rng_unchanged"],
                    serde_json::json!({"main":true,"mapgen":true,"scenario":true})
                );
            }
        }
    }
}

#[test]
fn the_adding_factory_and_the_live_strip_keep_the_same_named_classes_apart() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=C0\n[C0]\nSide=GDI\n\
         [BuildingTypes]\n0=Yard\n1=Works\n2=Shared\n[VehicleTypes]\n0=Shared\n\
         [Yard]\nStrength=1000\nTechLevel=-1\nFactory=BuildingType\nOwner=C0\n\
         [Works]\nStrength=1000\nTechLevel=-1\nFactory=UnitType\nOwner=C0\n\
         [Shared]\nStrength=100\nTechLevel=1\nOwner=C0\nCost=100\nSpeed=5\nBuildLimit=1\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let country = sim.interner.intern("C0");
    let owner = sim.interner.intern("H");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), true, 1000, 10));
    sim.session.set_current_house_for_test(Some(owner));
    let name = sim.interner.get("Shared").unwrap();
    let vehicle = BuildTypeId::new(name, ObjectCategory::Vehicle);
    let building = BuildTypeId::new(name, ObjectCategory::Building);
    for (factory, x, expected) in [
        ("Works", 8, &[vehicle][..]),
        ("Yard", 12, &[vehicle, building][..]),
    ] {
        let id = sim.spawn_object(factory, "H", x, 8, 0, &rules).unwrap();
        sim.discover_techno_for_test(id, owner, crate::sim::world::UninitContext::new(&rules));
        let additions = initial_construction_options(&sim, &rules);
        assert_eq!(additions, expected);
        let held = build_options_for_types(&sim, &rules, "H", additions.iter().copied());
        assert_eq!(held.len(), expected.len());
        let all = all_build_options_for_owner(&sim, &rules, "H");
        for key in expected {
            let item = held.iter().find(|opt| opt.build_type() == *key).unwrap();
            assert!(item.visible_in_sidebar());
            assert!(all.contains(item));
            assert_eq!(key.category, item.queue_category.object_category());
        }
    }
    let demand = crate::sim::production::Demand::new(owner, ProductionCategory::Vehicle, name, &[], 1);
    sim.production.demand_mut().push(demand);
    assert_eq!(sim.production.count_total(owner, ProductionCategory::Vehicle, name), 1);
    assert_eq!(sim.production.count_total(owner, ProductionCategory::Building, name), 0);
    let options = build_options_for_types(&sim, &rules, "H", [vehicle, building]);
    let limited = |key| options.iter().find(|opt| opt.build_type() == key).unwrap().at_build_limit;
    assert!(limited(vehicle));
    assert!(!limited(building));

    use crate::sim::command::{Command, ProductionEvent};
    for key in [vehicle, building] {
        let handle = rules.type_handle_in_category(key.category, "Shared").unwrap();
        for event in [ProductionEvent::Produce, ProductionEvent::Abandon] {
            let record = sim.encode_cameo_record(owner, event, key, &rules).unwrap();
            let request = crate::sim::ext_state::order_types::command_request(
                None,
                None,
                &sim.interner,
                &sim.session,
                &sim.houses,
                None,
                &rules,
                &Command::SynchronizedRecord { record },
            )
            .unwrap();
            assert_eq!(request.id, handle.0 as i32);
        }
    }
}
