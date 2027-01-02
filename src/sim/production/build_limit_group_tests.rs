//! Phobos BuildLimitGroup shared caps, options, extra limits and queue
//! enforcement without active-progress resets.

use super::*;
use crate::sim::house_state::HouseState;
use crate::sim::production::build_limit_group::{
    build_limit_group_reached, trim_build_limit_group_queues,
};
use crate::sim::production::{FactoryHolder, ProductionCategory};
use crate::sim::world::intern_rule_type_ids;

fn world_with(ini: &str) -> (Simulation, RuleSet, InternedId) {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(ini)).unwrap();
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let country = sim.interner.intern("C0");
    let owner = sim.interner.intern("H");
    sim.houses
        .register(HouseState::new(owner, 0, Some(country), true, 1000, 10));
    sim.session.set_current_house_for_test(Some(owner));
    (sim, rules, owner)
}

fn can(sim: &Simulation, rules: &RuleSet, owner: InternedId, name: &str) -> CanBuild {
    can_build(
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
        owner,
        rules.object(name).unwrap(),
        true,
        false,
    )
}

#[test]
fn shared_total_counts_member_factors() {
    let (mut sim, rules, owner) = world_with(
        "[Countries]\n0=C0\n[VehicleTypes]\n0=GI\n1=ZEALOT\n[GI]\nStrength=100\n\
         BuildLimitGroup.Types=GI,ZEALOT\nBuildLimitGroup.Nums=3\n\
         [ZEALOT]\nStrength=100\nBuildLimitGroup.Types=GI,ZEALOT\n\
         BuildLimitGroup.Nums=3\nBuildLimitGroup.Factor=2\n",
    );
    assert_eq!(can(&sim, &rules, owner, "ZEALOT"), CanBuild::Yes);
    sim.spawn_object("GI", "H", 8, 8, 0, &rules).unwrap();
    assert_eq!(can(&sim, &rules, owner, "GI"), CanBuild::Yes);
    assert_eq!(can(&sim, &rules, owner, "ZEALOT"), CanBuild::Yes);
    sim.spawn_object("ZEALOT", "H", 10, 8, 0, &rules).unwrap();
    // 1 * 1 + 1 * 2 = 3: both members now reach the shared cap.
    assert_eq!(can(&sim, &rules, owner, "GI"), CanBuild::AtLimit);
    assert_eq!(can(&sim, &rules, owner, "ZEALOT"), CanBuild::AtLimit);
    assert!(check_build_limit(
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
        rules.object("GI").unwrap(),
    ));
}

#[test]
fn content_if_any_match_blocks_every_member_and_can_be_overridden_per_type() {
    let (mut global_sim, global_rules, global_owner) = world_with(
        "[Countries]\n0=C0\n[VehicleTypes]\n0=A\n1=B\n\
         [General]\nBuildLimitGroup.ContentIfAnyMatch=yes\n\
         [A]\nStrength=100\nBuildLimitGroup.Types=A,B\nBuildLimitGroup.Nums=1,1\n\
         [B]\nStrength=100\nBuildLimitGroup.Types=A,B\nBuildLimitGroup.Nums=1,1\n",
    );
    global_sim
        .spawn_object("A", "H", 8, 8, 0, &global_rules)
        .unwrap();
    assert_eq!(
        can(&global_sim, &global_rules, global_owner, "A"),
        CanBuild::AtLimit
    );
    assert_eq!(
        can(&global_sim, &global_rules, global_owner, "B"),
        CanBuild::AtLimit
    );

    let (mut override_sim, override_rules, override_owner) = world_with(
        "[Countries]\n0=C0\n[VehicleTypes]\n0=A\n1=B\n\
         [General]\nBuildLimitGroup.ContentIfAnyMatch=yes\n\
         [A]\nStrength=100\nBuildLimitGroup.Types=A,B\nBuildLimitGroup.Nums=1,1\n\
         [B]\nStrength=100\nBuildLimitGroup.Types=A,B\nBuildLimitGroup.Nums=1,1\n\
         BuildLimitGroup.ContentIfAnyMatch=no\n",
    );
    override_sim
        .spawn_object("A", "H", 8, 8, 0, &override_rules)
        .unwrap();
    // A follows the global any-match default; B overrides it off and keeps
    // its own paired limit (still empty).
    assert_eq!(
        can(&override_sim, &override_rules, override_owner, "A"),
        CanBuild::AtLimit
    );
    assert_eq!(
        can(&override_sim, &override_rules, override_owner, "B"),
        CanBuild::Yes
    );
}

#[test]
fn content_any_match_off_requires_every_member_at_its_limit() {
    let (mut sim, rules, owner) = world_with(
        "[Countries]\n0=C0\n[VehicleTypes]\n0=A\n1=B\n\
         [A]\nStrength=100\nBuildLimitGroup.Types=A,B\nBuildLimitGroup.Nums=1,1\n\
         [B]\nStrength=100\nBuildLimitGroup.Types=A,B\nBuildLimitGroup.Nums=1,1\n",
    );
    sim.spawn_object("A", "H", 8, 8, 0, &rules).unwrap();
    // A is at its paired limit, but B is not: with ContentIfAnyMatch=false the
    // group is not full until every member's condition holds.
    assert_eq!(can(&sim, &rules, owner, "A"), CanBuild::Yes);
    assert_eq!(can(&sim, &rules, owner, "B"), CanBuild::Yes);
    sim.spawn_object("B", "H", 10, 8, 0, &rules).unwrap();
    assert_eq!(can(&sim, &rules, owner, "A"), CanBuild::AtLimit);
    assert_eq!(can(&sim, &rules, owner, "B"), CanBuild::AtLimit);
}

#[test]
fn content_any_match_checks_other_members_against_their_own_limits() {
    let (mut sim, rules, owner) = world_with(
        "[Countries]\n0=C0\n[VehicleTypes]\n0=A\n1=B\n\
         [General]\nBuildLimitGroup.ContentIfAnyMatch=yes\n\
         [A]\nStrength=100\nBuildLimitGroup.Types=A,B\nBuildLimitGroup.Nums=2,2\n\
         BuildLimitGroup.Factor=1\n\
         [B]\nStrength=100\nBuildLimitGroup.Types=A,B\nBuildLimitGroup.Nums=2,2\n\
         BuildLimitGroup.Factor=2\n",
    );
    sim.spawn_object("A", "H", 8, 8, 0, &rules).unwrap();
    // A has 1 of its 2 points; B's own 2-point Factor must not make A look
    // full when checking whether B may build.
    assert_eq!(can(&sim, &rules, owner, "B"), CanBuild::Yes);
    sim.spawn_object("A", "H", 10, 8, 0, &rules).unwrap();
    assert_eq!(can(&sim, &rules, owner, "A"), CanBuild::AtLimit);
    assert_eq!(can(&sim, &rules, owner, "B"), CanBuild::AtLimit);
}

#[test]
fn group_member_count_ignores_deploy_partner_before_owned_reaches_cap() {
    let (mut sim, rules, owner) = world_with(
        "[Countries]\n0=C0\n[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n\
         [MCV]\nStrength=100\nDeploysInto=YARD\n\
         BuildLimitGroup.Types=MCV\nBuildLimitGroup.Nums=1\n\
         [YARD]\nStrength=1000\nUndeploysInto=MCV\n",
    );
    sim.spawn_object("YARD", "H", 8, 8, 0, &rules).unwrap();
    // A deployed partner is not part of the owned count; only an owned MCV
    // fills the group.
    assert_eq!(can(&sim, &rules, owner, "MCV"), CanBuild::Yes);
    sim.spawn_object("MCV", "H", 12, 8, 0, &rules).unwrap();
    assert_eq!(can(&sim, &rules, owner, "MCV"), CanBuild::AtLimit);
}

#[test]
fn extra_limit_nums_apply_per_owned_extra_with_max_count_and_max_num() {
    let (mut sim, rules, owner) = world_with(
        "[Countries]\n0=C0\n[VehicleTypes]\n0=A\n[BuildingTypes]\n0=FACTORY\n\
         [A]\nStrength=100\nBuildLimitGroup.Types=A\nBuildLimitGroup.Nums=2\n\
         BuildLimitGroup.ExtraLimit.Types=FACTORY\nBuildLimitGroup.ExtraLimit.Nums=2\n\
         BuildLimitGroup.ExtraLimit.MaxCount=2\nBuildLimitGroup.ExtraLimit.MaxNum=5\n\
         [FACTORY]\nStrength=1000\n",
    );
    for x in [6, 10, 14] {
        sim.spawn_object("FACTORY", "H", x, 8, 0, &rules).unwrap();
    }
    // Three factories exist, MaxCount caps at 2 -> +4, MaxNum caps that at 5.
    assert!(!build_limit_group_reached(
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &sim.houses,
        &rules,
        owner,
        rules.object("A").unwrap(),
    ));
    for x in [6, 10, 14, 18] {
        sim.spawn_object("A", "H", x, 16, 0, &rules).unwrap();
    }
    assert_eq!(can(&sim, &rules, owner, "A"), CanBuild::Yes);
    sim.spawn_object("A", "H", 22, 16, 0, &rules).unwrap();
    assert_eq!(can(&sim, &rules, owner, "A"), CanBuild::AtLimit);
}

#[test]
fn queue_matching_blocks_admission_and_trims_waiting_orders() {
    let (mut sim, rules, owner) = world_with(
        "[Countries]\n0=C0\n[VehicleTypes]\n0=A\n\
         [A]\nStrength=100\nBuildLimitGroup.Types=A\nBuildLimitGroup.Nums=2\n\
         BuildLimitGroup.NotBuildableIfQueueMatch=yes\n",
    );
    sim.spawn_object("A", "H", 8, 8, 0, &rules).unwrap();
    let type_id = sim.interner.get("A").unwrap();
    let category = ProductionCategory::Vehicle;
    assert!(
        sim.production
            .factories_mut()
            .test_enqueue_kernel(owner, category, type_id, 0, 0)
    );
    // Three waiting orders while one A is owned: the active factory object
    // is not linked to an entity yet, so only cached owned + waiting count.
    for order in 1..=3 {
        sim.production
            .factories_mut()
            .test_enqueue_kernel(owner, category, type_id, order, 0);
    }
    let progress = 7;
    sim.production
        .factories_mut()
        .test_factory_mut(owner, category)
        .unwrap()
        .set_progress_for_test(progress);
    assert_eq!(can(&sim, &rules, owner, "A"), CanBuild::AtLimit);
    let removed = trim_build_limit_group_queues(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.production,
        &sim.houses,
        &rules,
        owner,
        category,
    );
    assert!(removed);
    let factory = sim
        .production
        .factories()
        .factory(FactoryHolder::House(owner, category))
        .unwrap();
    assert_eq!(factory.queue().len(), 1);
    assert_eq!(factory.progress(), progress);
    assert!(factory.object().is_some());
    assert_eq!(can(&sim, &rules, owner, "A"), CanBuild::AtLimit);
}

#[test]
fn queue_match_off_ignores_orders_until_owned_reaches_the_cap() {
    let (mut sim, rules, owner) = world_with(
        "[Countries]\n0=C0\n[VehicleTypes]\n0=A\n\
         [A]\nStrength=100\nBuildLimitGroup.Types=A\nBuildLimitGroup.Nums=2\n",
    );
    let type_id = sim.interner.get("A").unwrap();
    let category = ProductionCategory::Vehicle;
    assert!(
        sim.production
            .factories_mut()
            .test_enqueue_kernel(owner, category, type_id, 0, 0)
    );
    for order in 1..=3 {
        sim.production
            .factories_mut()
            .test_enqueue_kernel(owner, category, type_id, order, 0);
    }
    let progress = 9;
    sim.production
        .factories_mut()
        .test_factory_mut(owner, category)
        .unwrap()
        .set_progress_for_test(progress);

    // With queue matching off, waiting orders are ignored and pile up until
    // the owned count itself reaches the cap.
    assert_eq!(can(&sim, &rules, owner, "A"), CanBuild::Yes);
    let removed = trim_build_limit_group_queues(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.production,
        &sim.houses,
        &rules,
        owner,
        category,
    );
    assert!(!removed);
    assert_eq!(
        sim.production
            .factories()
            .factory(FactoryHolder::House(owner, category))
            .unwrap()
            .queue()
            .len(),
        3
    );

    // One live A is still below the cap of two, so all waiting orders stay.
    sim.spawn_object("A", "H", 8, 8, 0, &rules).unwrap();
    assert_eq!(can(&sim, &rules, owner, "A"), CanBuild::Yes);
    assert!(!trim_build_limit_group_queues(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.production,
        &sim.houses,
        &rules,
        owner,
        category,
    ));
    assert_eq!(
        sim.production
            .factories()
            .factory(FactoryHolder::House(owner, category))
            .unwrap()
            .queue()
            .len(),
        3
    );

    // Once two live A's reach the cap, waiting orders are dropped while the
    // active factory object keeps its progress.
    sim.spawn_object("A", "H", 10, 8, 0, &rules).unwrap();
    assert_eq!(can(&sim, &rules, owner, "A"), CanBuild::AtLimit);
    let removed = trim_build_limit_group_queues(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.production,
        &sim.houses,
        &rules,
        owner,
        category,
    );
    assert!(removed);
    let factory = sim
        .production
        .factories()
        .factory(FactoryHolder::House(owner, category))
        .unwrap();
    assert_eq!(factory.queue().len(), 0);
    assert_eq!(factory.progress(), progress);
    assert!(factory.object().is_some());
}

#[test]
fn shared_queue_trim_runs_once_across_production_categories() {
    let (mut sim, rules, owner) = world_with(
        "[Countries]\n0=C0\n[InfantryTypes]\n0=GI\n[VehicleTypes]\n0=HTNK\n\
         [GI]\nStrength=100\nBuildLimitGroup.Types=GI,HTNK\n\
         BuildLimitGroup.Nums=2\nBuildLimitGroup.NotBuildableIfQueueMatch=yes\n\
         [HTNK]\nStrength=100\nBuildLimitGroup.Types=GI,HTNK\n\
         BuildLimitGroup.Nums=2\nBuildLimitGroup.NotBuildableIfQueueMatch=yes\n",
    );
    let gi = sim.interner.get("GI").unwrap();
    let htnk = sim.interner.get("HTNK").unwrap();
    let infantry = ProductionCategory::Infantry;
    let vehicle = ProductionCategory::Vehicle;
    {
        let factories = sim.production.factories_mut();
        // Active orders are already owned; waiting orders interleave across
        // categories: GI is enqueued before the two HTNK orders.
        assert!(factories.test_enqueue_kernel(owner, infantry, gi, 0, 0));
        assert!(factories.test_enqueue_kernel(owner, vehicle, htnk, 1, 0));
        factories.test_enqueue_kernel(owner, infantry, gi, 2, 0);
        factories.test_enqueue_kernel(owner, vehicle, htnk, 3, 0);
        factories.test_enqueue_kernel(owner, vehicle, htnk, 4, 0);
    }
    let progress = 11;
    sim.production
        .factories_mut()
        .test_factory_mut(owner, vehicle)
        .unwrap()
        .set_progress_for_test(progress);

    // Asking to trim only Infantry still reconciles the single shared group
    // across both categories: GI#2 and HTNK#3 fit the cap; HTNK#4 is dropped.
    assert!(trim_build_limit_group_queues(
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.production,
        &sim.houses,
        &rules,
        owner,
        infantry,
    ));
    let gi_factory = sim
        .production
        .factories()
        .factory(FactoryHolder::House(owner, infantry))
        .unwrap();
    let htnk_factory = sim
        .production
        .factories()
        .factory(FactoryHolder::House(owner, vehicle))
        .unwrap();
    assert_eq!(gi_factory.queue().len(), 1);
    assert_eq!(htnk_factory.queue().len(), 1);
    assert_eq!(htnk_factory.queue()[0].enqueue_order, 3);
    assert_eq!(htnk_factory.progress(), progress);
    assert!(htnk_factory.object().is_some());
    assert!(gi_factory.object().is_some());
}

#[test]
fn upgrade_build_limit_groups_count_slots_on_every_powers_up_host() {
    let (mut sim, rules, owner) = world_with(
        "[Countries]\n0=C0\n[General]\nPhobos=yes\n\
         [BuildingTypes]\n0=HOST_A\n1=HOST_B\n2=UPGRADE\n\
         [HOST_A]\nStrength=1000\nOwner=C0\nUpgrades=1\n\
         [HOST_B]\nStrength=1000\nOwner=C0\nUpgrades=1\n\
         [UPGRADE]\nStrength=100\nOwner=C0\nPowersUp.Buildings=HOST_A,HOST_B\n\
         BuildLimitGroup.Types=UPGRADE\nBuildLimitGroup.Nums=2\n",
    );
    let host_a = sim.spawn_object("HOST_A", "H", 8, 8, 0, &rules).unwrap();
    let host_b = sim.spawn_object("HOST_B", "H", 12, 8, 0, &rules).unwrap();
    let upgrade = sim.interner.get("UPGRADE").unwrap();
    let object = rules.object("UPGRADE").unwrap();
    let reached = |sim: &Simulation| {
        build_limit_group_reached(
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.houses,
            &rules,
            owner,
            object,
        )
    };
    assert!(!reached(&sim));
    sim.substrate
        .entities
        .get_mut(host_a)
        .unwrap()
        .set_building_upgrades_for_test(1, [Some(upgrade), None, None]);
    assert!(
        !reached(&sim),
        "one slot on the first host is below the cap"
    );
    sim.substrate
        .entities
        .get_mut(host_b)
        .unwrap()
        .set_building_upgrades_for_test(1, [Some(upgrade), None, None]);
    assert!(reached(&sim), "the second host's installed slot counts too");
}
