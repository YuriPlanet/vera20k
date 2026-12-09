//! House production control (RFC 0001 0.3.0) on the retail XMP03T4: the
//! `IgnorePrerequisites` and `InstantProduction` writes, a house
//! `BuildTimeMultiplier` modifier, a `ProductionAllowed` grant and the
//! viewpoint's `ProductionQueued`.

use super::SimExtModulesExt;
use super::tests::{gi_duel, prop};
use super::{ModuleSource, house_ref, type_ref};
use crate::sim::intern::InternedId;
use crate::sim::production::ProductionCategory;
use crate::sim::world::Simulation;
use vera20k_wasm_ext::{NAME_TECHNO_TYPE, SimHost, Status};

fn buildable(
    sim: &Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    house: InternedId,
    name: &str,
) -> bool {
    crate::sim::production::buildable_by_player(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        &sim.ext_modules,
        rules,
        house,
        rules.object(name).expect("a retail type"),
    )
}

/// `IgnorePrerequisites` opens a GI to the Americans, who own no barracks,
/// and asks for their tech-tree recheck; clearing it closes him again.
/// `InstantProduction` with the infantry bit finishes their queued GI in
/// the Factory sweep, which the vehicle bit alone does not.
#[test]
#[ignore = "slow; CI runs it"]
fn house_controls_open_the_gates_and_finish_builds() {
    let Some((mut scene, _, _)) = gi_duel() else {
        return;
    };
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scene.runtime;
    let rules = &resources.rules;
    let americans = sim.interner.get("Americans").expect("Americans");
    let index = sim.houses.index_of(americans).expect("index");
    let house = house_ref(index);
    assert!(!buildable(sim, rules, americans, "E1"));
    let set = |sim: &mut Simulation, name: &str, value: i64| {
        sim.with_module_host(rules, ModuleSource::Mod, |host| {
            host.set(house, prop(name), value)
        })
        .expect("a valid write")
    };
    sim.houses
        .get_mut(&americans)
        .expect("house")
        .take_tech_recheck();
    assert_eq!(set(sim, "IgnorePrerequisites", 1), Status::Ok);
    assert!(sim.houses[&americans].tech_recheck_pending());
    assert!(buildable(sim, rules, americans, "E1"));
    assert_eq!(set(sim, "IgnorePrerequisites", 0), Status::Ok);
    assert!(!buildable(sim, rules, americans, "E1"));

    let e1 = sim.interner.intern("E1");
    assert!(sim.production.factories_mut().test_enqueue_kernel(
        americans,
        ProductionCategory::Infantry,
        e1,
        0,
        200
    ));
    // A started build runs once resumed, as the build start resumes it.
    sim.production
        .factories_mut()
        .test_factory_mut(americans, ProductionCategory::Infantry)
        .expect("the infantry factory")
        .set_suspended_for_test(false);
    let ready = |sim: &mut Simulation| {
        sim.with_module_host(rules, ModuleSource::Mod, |host| {
            host.reader().read(house, prop("Factory.Infantry.Ready"))
        })
        .expect("a valid read")
    };
    let sweep = |sim: &mut Simulation| {
        crate::sim::production::step_factories(
            &mut sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.ext_modules,
            &mut sim.houses,
        )
    };
    assert_eq!(set(sim, "InstantProduction", 1 << 3), Status::Ok);
    sweep(sim);
    assert_eq!(ready(sim), (0, Status::Ok));
    assert_eq!(set(sim, "InstantProduction", 1 << 2), Status::Ok);
    sweep(sim);
    assert_eq!(ready(sim), (1, Status::Ok));
    assert_eq!(
        sim.with_module_host(rules, ModuleSource::Mod, |host| {
            host.reader().read(house, prop("InstantProduction"))
        }),
        Ok((1 << 2, Status::Ok))
    );
}

/// A `BuildTimeMultiplier` modifier takes a house, not an object, composes
/// into the house's factor and lifts with `unmodify`.
#[test]
#[ignore = "slow; CI runs it"]
fn a_house_build_time_modifier_composes_and_lifts() {
    let Some((mut scene, gi, _)) = gi_duel() else {
        return;
    };
    let runtime = &mut scene.runtime;
    let rules = &runtime.resources.rules;
    let sim = &mut runtime.simulation;
    let americans = sim.interner.get("Americans").expect("Americans");
    let house = house_ref(sim.houses.index_of(americans).expect("index"));
    let half = 1 << 15;
    sim.with_module_host(rules, ModuleSource::Mod, |host| {
        let factor = prop("BuildTimeMultiplier");
        assert_eq!(
            host.modify(gi as i64, factor, 1, half, -1, 0, 0),
            Ok((0, Status::Refused))
        );
        assert_eq!(host.set(house, factor, half), Ok(Status::Refused));
        let (handle, status) = host
            .modify(house, factor, 1, half, -1, 0, 0)
            .expect("valid");
        assert_eq!(status, Status::Ok);
        assert_eq!(host.get(house, factor), Ok((half, Status::Ok)));
        assert_eq!(host.unmodify(handle), Ok(Status::Ok));
        assert_eq!(host.get(house, factor), Ok((1 << 16, Status::Ok)));
    });
    assert_eq!(sim.houses[&americans].module_build_time_factor(), 1 << 16);
}

/// A `ProductionAllowed` answer of 2 lifts the gates for its type alone;
/// `ProductionQueued` counts the viewpoint's copies of a type.
#[test]
fn a_production_grant_opens_one_type() {
    let Some((mut scene, _, _)) = gi_duel() else {
        return;
    };
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scene.runtime;
    let rules = &resources.rules;
    let americans = sim.interner.get("Americans").expect("Americans");
    let index = sim.houses.index_of(americans).expect("index");
    let e1 = rules.type_handle("E1").expect("E1").0;
    sim.production_allowed_step(|_, _| {
        let mut grants = crate::sim::trigger_runtime::ProductionAnswers::default();
        grants.keep(index as u32, e1, 2);
        grants
    });
    assert!(buildable(sim, rules, americans, "E1"));
    assert!(!buildable(sim, rules, americans, "E2"));
    assert_eq!(super::decide::allow_or_grant(2), Some(2));
    assert_eq!(super::decide::allow(2), None);

    let gi = sim.interner.intern("E1");
    let factories = sim.production.factories_mut();
    factories.test_enqueue_kernel(americans, ProductionCategory::Infantry, gi, 0, 200);
    factories.test_enqueue_kernel(americans, ProductionCategory::Infantry, gi, 1, 200);
    let queued = sim
        .with_module_host(rules, ModuleSource::Mod, |host| {
            host.reader().read_in(
                type_ref(NAME_TECHNO_TYPE, e1),
                prop("ProductionQueued"),
                super::View {
                    house: Some(index),
                    ..Default::default()
                },
            )
        })
        .expect("a valid read");
    assert_eq!(queued, (2, Status::Ok));
}

/// In a match `rules_set` writes the allowlisted production keys and
/// refuses the rest.
#[test]
#[ignore = "slow; CI runs it"]
fn rules_set_in_a_match_writes_the_production_keys() {
    let Some((mut scene, _, _)) = gi_duel() else {
        return;
    };
    let runtime = &mut scene.runtime;
    let rules = &runtime.resources.rules;
    let sim = &mut runtime.simulation;
    sim.with_module_host(rules, ModuleSource::Mod, |host| {
        assert_eq!(
            host.rules_set("General", "BuildSpeed", "0.05"),
            Ok(Status::Ok)
        );
        assert_eq!(
            host.rules_set("E1", "BuildTimeMultiplier", "2"),
            Ok(Status::Ok)
        );
        assert_eq!(host.rules_set("E1", "Cost", "1"), Ok(Status::Refused));
        assert_eq!(
            host.rules_set("NOSUCHTYPE", "BuildTimeMultiplier", "1"),
            Ok(Status::NotFound)
        );
    });
    let live = sim.production.live_rules();
    assert_ne!(live.build_speed(rules), rules.production.build_speed);
    assert_eq!(
        live.build_time_multiplier(rules.object("E1").expect("E1"))
            .bits(),
        2.0f32.to_bits()
    );
}
