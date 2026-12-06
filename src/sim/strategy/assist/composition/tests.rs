use super::*;

use crate::sim::world::Simulation;

/// The retail rival arena, needed to field real object types. The rules
/// come from the repository's own `ini/` snapshot, so the lines' choices are
/// regression tested without a retail install.
fn arena(seed: u64) -> Option<(Simulation, RuleSet)> {
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules()?;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, seed);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    Some((sim, rules))
}

fn ledger(rules: &RuleSet, sim: &Simulation, owner: InternedId) -> Census {
    let mut census = Census::default();
    census.refresh(
        &crate::rules::unit_role::RoleTable::build(rules),
        rules,
        &Observation::new(sim, owner),
    );
    census
}

#[test]
fn ap020_r5e_recovery_holds_stock_but_releases_proven_restriction(){
    let (mut sim,rules)=arena(0xA218).expect("retail fixture required");
    let owner=sim.interner.intern("Americans");
    for (name,x,y) in [("GACNST",8,8),("GAPOWR",16,8),("GAPILE",8,16)]{
        sim.spawn_object(name,"Americans",x,y,255,&rules).expect("base fixture");
    }
    sim.houses.get_mut(&owner).unwrap().economy_mut().set_credits_for_test(5000);
    sim.houses.get_mut(&owner).unwrap().set_tech_level_for_test(3);
    let budget=Budget{free:5000,committed:0,income:Some(0)};
    // Identical owner, roster, wallet and objective. Only the native live
    // rule changes; no manually forced field-operation state or new budget.
    let run=|sim:&Simulation,unrelated:bool| {
        let obs=Observation::new(sim,owner);
        let mut brain=AssistBrain::new(0xA218);
        brain.census=ledger(&rules,sim,owner);
        if unrelated{
            brain.census.lines[super::super::census::LINE_BUILDING].product=
                obs.type_id("GAPILE");
        }
        assert!(brain.census.yards>0&&brain.census.refineries==0);
        brain.director.observe(obs.tick(),super::super::strategy::Signals{
            yards:1,refineries:0,harvesters:0,..Default::default()
        });
        assert!(brain.director.recovering_income());
        let mut out=Outbox::default();
        let remaining=fill_lines(&mut brain,&rules,&obs,&budget,&mut out);
        (remaining,out)
    };
    let (remaining,normal)=run(&sim,true);
    assert_eq!(remaining.free,0,"preserve the original first-bay hold");
    assert!(normal.intents.is_empty());
    for name in rules.type_array_ids(ObjectCategory::Building){
        let ty=rules.object_in_category(ObjectCategory::Building,name).unwrap();
        if ty.resource_destination{sim.supply_object_tech_level_for_test(ty,-1);}
    }
    let (remaining,restricted)=run(&sim,true);
    let obs=Observation::new(&sim,owner);
    assert!(restricted.intents.iter().any(|intent|matches!(intent,Intent::QueueProduction{type_id}
        if obs.object_type(&rules,*type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Infantry
            &&obs.can_build(&rules,ty,true)==CanBuild::Yes&&obs.has_producer(&rules,ty)))),
        "the confirmed impossible bay must not freeze a legal infantry line: {:?}",restricted.intents);
    assert!(remaining.free<budget.free&&remaining.free>=0);
    assert!(restricted.intents.iter().all(|intent|!matches!(intent,
        Intent::QueueProduction{type_id} if obs.object_type(&rules,*type_id)
            .is_some_and(|ty|ty.resource_destination))));
}

#[test]
fn same_frame_unit_proposals_share_the_native_line_without_double_charging() {
    let Some((mut sim, rules)) = arena(0xA17) else { return; };
    let owner = sim.interner.intern("Americans");
    for (name, x, y) in [("GACNST",8,8),("GAPOWR",12,8),
        ("GAPILE",16,8),("GAREFN",8,16),("GAWEAP",16,16)] {
        sim.spawn_object(name,"Americans",x,y,255,&rules).expect(name);
    }
    sim.houses.get_mut(&owner).unwrap().economy_mut().set_credits_for_test(10_000);
    let obs=Observation::new(&sim,owner);
    let e1=sim.interner().get("E1").expect("GI");
    let engineer=sim.interner().get("ENGINEER").expect("engineer");
    let tank=sim.interner().get("MTNK").expect("Grizzly");
    let pick=|id| Some((obs.object_type(&rules,id).expect("retail type"),id));
    let mut budget=Budget { free:10_000,committed:0,income:Some(1200) };
    let mut out=Outbox::default();
    assert!(queue_unit(&rules,&obs,&mut budget,&mut out,pick(engineer)));
    let after=budget;
    assert!(!queue_unit(&rules,&obs,&mut budget,&mut out,pick(e1)));
    assert_eq!(budget,after);
    assert!(queue_unit(&rules,&obs,&mut budget,&mut out,pick(tank)));
    assert_eq!(out.intents.len(),2);
}

/// The production line must really obey the strategic income-recovery
/// directive, not only show it in the log. A cheap soldier may not take
/// the credits reserved for the house's *last* miner.
#[test]
fn the_last_miner_is_queued_before_any_new_soldier() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (8_u16, 8_u16)),
        ("GAPOWR", (12, 8)),
        ("GAREFN", (16, 8)),
        ("GAWEAP", (8, 16)),
        ("GAPILE", (16, 16)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("spawn {name}"));
    }
    sim.houses.get_mut(&owner).unwrap().economy_mut()
        .set_credits_for_test(3_000);
    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    assert_eq!(brain.census.harvesters, 0);
    let obs = Observation::new(&sim, owner);
    brain.director.observe(obs.tick(), super::super::strategy::Signals {
        yards: 1, refineries: 1, harvesters: 0, ..Default::default()
    });
    let budget = Budget { free: 3_000, committed: 0, income: None };
    let mut out = Outbox::default();
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);
    let first = out.intents.iter().find_map(|intent| match intent {
        Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
        _ => None,
    });
    assert_eq!(first, Some("CMIN"),
        "the war factory buys income before the infantry line spends it: {:?}", out.intents);
}

#[test]
fn a_buildable_replacement_mcv_gets_the_last_three_thousand_credits() {
    let rules = crate::rules::retail_ini_fixture::retail_rulesmd_rules().expect("retail rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA17);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner.intern("Americans");
    for (name, x, y) in [
        ("GAWEAP", 8, 8), ("GADEPT", 16, 8), ("GAPILE", 16, 16),
    ] {
        sim.spawn_object(name, "Americans", x, y, 255, &rules).expect(name);
    }
    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    brain.director.observe(0, super::super::strategy::Signals::default());
    let obs = Observation::new(&sim, owner);
    let budget = Budget { free: 3_000, committed: 0, income: None };
    let mut out = Outbox::default();
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);
    let type_id = sim.interner.get("AMCV").expect("Allied MCV");
    assert_eq!(out.intents, vec![Intent::QueueProduction { type_id }]);
}

#[test]
fn the_last_miner_saves_money_instead_of_spending_on_infantry() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (8_u16, 8_u16)),
        ("GAPOWR", (12, 8)),
        ("GAREFN", (16, 8)),
        ("GAWEAP", (8, 16)),
        ("GAPILE", (16, 16)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("spawn {name}"));
    }
    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    brain.director.observe(obs.tick(), super::super::strategy::Signals {
        yards: 1, refineries: 1, harvesters: 0, ..Default::default()
    });
    let budget = Budget { free: 250, committed: 0, income: None };
    let mut out = Outbox::default();
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);
    assert!(out.intents.iter().all(|intent| !matches!(intent, Intent::QueueProduction { .. })),
        "when the last miner cannot be bought, retain the wallet instead: {:?}", out.intents);
}

/// The barracks is a line that fires. Before the floor, an army with no
/// infantry counted as short of nothing — the vehicle ranking answered
/// every job — and the barracks stood idle for the whole match.
#[test]
fn a_barracks_below_the_infantry_share_makes_soldiers() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
        .expect("a yard");
    sim.spawn_object("GAPOWR", "Americans", 20, 16, 255, &rules)
        .expect("a power plant");
    sim.spawn_object("GAPILE", "Americans", 24, 16, 255, &rules)
        .expect("a barracks");
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(3_000);

    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let mut out = Outbox::default();
    let budget = Budget {
        committed: 0,
        free: obs.credits(),
        income: None,
    };
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

    let queued: Vec<&str> = out
        .intents
        .iter()
        .filter_map(|intent| match intent {
            Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
            _ => None,
        })
        .collect();
    assert_eq!(queued.len(), 1, "the idle barracks starts one build");
    let ty = rules.object(queued[0]).expect("a rules type");
    assert_eq!(
        ty.category,
        ObjectCategory::Infantry,
        "the barracks makes a soldier, not nothing: {}",
        queued[0]
    );
}

/// A house with no factory of a category has nothing to fill: the type
/// filter is `CanBuild`, and a type with no factory of its category in the
/// house's hands answers No. Without that, every frame would queue a
/// request the simulation refuses.
#[test]
fn a_house_with_no_factory_queues_nothing() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
        .expect("a yard");
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(5_000);

    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let mut out = Outbox::default();
    let budget = Budget {
        committed: 0,
        free: obs.credits(),
        income: None,
    };
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

    assert!(
        out.intents.is_empty(),
        "no barracks, no war factory, nothing to start: {:?}",
        out.intents
    );
}

/// A rich house with an idle war factory starts a vehicle. The cheapest
/// price band holds no fighting vehicle at all, so picking the thinnest band
/// and giving up when it is empty is how the factory went idle for a whole
/// match while the wallet filled up.
#[test]
fn a_rich_house_with_an_idle_war_factory_starts_a_vehicle() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
        .expect("a yard");
    sim.spawn_object("GAPOWR", "Americans", 20, 16, 255, &rules)
        .expect("a power plant");
    sim.spawn_object("GAWEAP", "Americans", 24, 16, 255, &rules)
        .expect("a war factory");
    // A bay and the two miners it keeps busy, so the harvester arm of the
    // vehicle line is satisfied and the fighting rank is what is asked.
    sim.spawn_object("GAREFN", "Americans", 16, 24, 255, &rules)
        .expect("a refinery");
    for cell in [(24u16, 24u16), (26, 24)] {
        sim.spawn_object("CMIN", "Americans", cell.0, cell.1, 255, &rules)
            .expect("a Chrono Miner");
    }
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(4_000);

    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let mut out = Outbox::default();
    let budget = Budget {
        committed: 0,
        free: obs.credits(),
        income: None,
    };
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

    let queued: Vec<&str> = out
        .intents
        .iter()
        .filter_map(|intent| match intent {
            Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
            _ => None,
        })
        .collect();
    assert_eq!(queued.len(), 1, "one line, one build: {:?}", out.intents);
    let ty = rules.object(queued[0]).expect("a rules type");
    assert!(
        ty.category == ObjectCategory::Vehicle && !ty.naval,
        "the war factory makes a land vehicle: {}",
        queued[0]
    );
    assert!(
        !ty.resource_gatherer,
        "the miners are already at the bays: {}",
        queued[0]
    );
}

/// A house that already owns a few of the dearest cheap vehicle does not buy
/// another: with nothing short, the pick is the type it holds fewest of. One
/// type forever — the "still the IFV thing" in a play test — is what the old
/// ranking did, because the dearest type inside the thinnest band always won
/// the tie against itself.
#[test]
fn the_vehicle_line_does_not_buy_one_type_forever() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (8u16, 8u16)),
        ("GAPOWR", (12, 8)),
        ("GAREFN", (16, 8)),
        ("GAWEAP", (8, 16)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("{name}"));
    }
    for cell in [(16u16, 16u16), (18, 16)] {
        sim.spawn_object("CMIN", "Americans", cell.0, cell.1, 255, &rules)
            .expect("a Chrono Miner");
    }
    for cell in [(20u16, 16u16), (22, 16), (24, 16)] {
        sim.spawn_object("MTNK", "Americans", cell.0, cell.1, 255, &rules)
            .expect("a Grizzly");
    }
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(6_000);

    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let mut out = Outbox::default();
    let budget = Budget {
        committed: 0,
        free: obs.credits(),
        income: None,
    };
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

    let queued: Vec<&str> = out
        .intents
        .iter()
        .filter_map(|intent| match intent {
            Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
            _ => None,
        })
        .collect();
    assert_eq!(queued.len(), 1, "{:?}", out.intents);
    assert_ne!(
        queued[0], "MTNK",
        "three of them already stand, so the line buys something else"
    );
}

/// The aircraft line is a line like any other once its plant stands. The
/// plant is the rules' own `Factory=AircraftType` building —
/// `build::line_factory`, not a name list — and for the Americans that is
/// `AMRADR` (`RequiredHouses=Americans`), while `GAAIRC` is refused by
/// `ForbiddenHouses=Americans` (ini/rulesmd.ini:11822).
#[test]
fn an_aircraft_line_makes_an_aircraft_once_the_hangar_stands() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (8u16, 8u16)),
        ("GAPOWR", (12, 8)),
        ("GAREFN", (16, 8)),
        ("GAWEAP", (8, 16)),
        ("AMRADR", (14, 16)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("{name}"));
    }
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(6_000);

    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let mut out = Outbox::default();
    let budget = Budget {
        committed: 0,
        free: obs.credits(),
        income: None,
    };
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

    let aircraft: Vec<&str> = out
        .intents
        .iter()
        .filter_map(|intent| match intent {
            Intent::QueueProduction { type_id } => {
                let ty = obs.object_type(&rules, *type_id)?;
                (ty.category == ObjectCategory::Aircraft)
                    .then(|| sim.interner().resolve(*type_id))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        aircraft.len(),
        1,
        "an idle air force command HQ starts an aircraft: {:?}",
        out.intents
    );
}

/// An army that already holds its share of infantry stops buying it, so
/// the wallet can reach the price of a tank. A soldier is a tenth of a
/// tank, so a barracks left to itself spends every credit the house earns
/// on infantry and the war factory never gets to buy anything — the "only
/// ever infantry" army.
#[test]
fn an_army_past_its_infantry_share_buys_the_vehicle_instead() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (16u16, 16u16)),
        ("GAPOWR", (12, 16)),
        ("GAPILE", (20, 16)),
        ("GAWEAP", (24, 16)),
        // The bays have their harvesters, so the vehicle line is free to
        // spend on the army rather than on income.
        ("CMIN", (28, 16)),
        ("CMIN", (30, 16)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("{name}"));
    }
    // Six soldiers and nothing else: past the ceiling, not past the floor.
    for index in 0..6u16 {
        sim.spawn_object("E1", "Americans", 20 + index, 24, 255, &rules)
            .expect("a soldier");
    }
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(3_000);

    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let mut out = Outbox::default();
    let budget = Budget {
        committed: 0,
        free: obs.credits(),
        income: None,
    };
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

    let queued: Vec<&str> = out
        .intents
        .iter()
        .filter_map(|intent| match intent {
            Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
            _ => None,
        })
        .collect();
    for name in &queued {
        let ty = rules.object(name).expect("a rules type");
        assert_ne!(
            ty.category,
            ObjectCategory::Infantry,
            "the barracks stops past the ceiling: {name}"
        );
    }
    assert!(
        queued
            .iter()
            .any(|name| rules.object(name).expect("a rules type").category
                == ObjectCategory::Vehicle),
        "the wallet reaches the war factory: {queued:?}"
    );
}

/// The same army with a wallet the war factory cannot reach keeps the
/// barracks turning.
///
/// The ceiling is there to save the wallet for a tank. Saving it for a
/// tank the line cannot pay for is a base producing nothing at all: the
/// barracks waiting out its ceiling and the war factory waiting out the
/// vehicle's price, both idle. The ceiling only bites at the price of one
/// line vehicle, and under it the barracks keeps its own line running.
#[test]
fn a_barracks_holds_while_the_wallet_is_below_the_war_factory() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (16u16, 16u16)),
        ("GAPOWR", (12, 16)),
        ("GAPILE", (20, 16)),
        ("GAWEAP", (24, 16)),
        ("CMIN", (28, 16)),
        ("CMIN", (30, 16)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("{name}"));
    }
    for index in 0..6u16 {
        sim.spawn_object("E1", "Americans", 20 + index, 24, 255, &rules)
            .expect("a soldier");
    }
    let obs = Observation::new(&sim, owner);
    let floor = crate::sim::strategy::assist::economy::line_vehicle_floor(&rules, &obs).expect("the side has a line vehicle");
    let under = floor.saturating_sub(100).max(INFANTRY_MIN_CREDITS);
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(under);

    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let mut out = Outbox::default();
    let budget = Budget {
        committed: 0,
        free: obs.credits(),
        income: None,
    };
    assert!(
        budget.free < floor,
        "the war factory cannot buy: {budget:?} against {floor}"
    );
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

    let queued: Vec<&str> = out
        .intents
        .iter()
        .filter_map(|intent| match intent {
            Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
            _ => None,
        })
        .collect();
    assert!(
        !queued
            .iter()
            .any(|name| rules.object(name).expect("a rules type").category
                == ObjectCategory::Infantry),
        "a soldier here would put the saving back: {queued:?}"
    );
}

/// A house with no dog makes one, before it makes anything else.
///
/// The dog is the cheapest pair of eyes the house has and the only early
/// answer to an enemy engineer walking into the base: a house that opens
/// with its own engineer instead loses the capture race without noticing it
/// was in one, and the engineer it paid for walks into a building the other
/// side already took.
#[test]
fn a_barracks_opens_with_the_dog() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (16u16, 16u16)),
        ("GAPOWR", (12, 16)),
        ("GAPILE", (20, 16)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("{name}"));
    }
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(3_000);

    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    let obs = Observation::new(&sim, owner);
    let budget = Budget {
        committed: 0,
        free: obs.credits(),
        income: None,
    };
    let mut out = Outbox::default();
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

    let made: Vec<&str> = out
        .intents
        .iter()
        .filter_map(|intent| match intent {
            Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
            _ => None,
        })
        .collect();
    assert!(
        made.iter().any(|name| rules
            .object(name)
            .is_some_and(|ty| ty.not_human && ty.natural)),
        "the opening infantry is the dog: {made:?}"
    );
}

/// A spy is not an engineer.
///
/// `Infiltrate=` is forced on `Engineer=`, `C4=` and `Agent=` by retail's
/// own ReadINI postpass, so counting the house's spies with the
/// infiltrator tag counted its engineers as spies: with both engineers and
/// both dogs the house already read as holding a spy, the infantry line's
/// tool picker answered nothing at all, and not one spy was ever built.
#[test]
fn a_house_with_its_engineers_and_dogs_still_builds_a_spy() {
    let Some((mut sim, rules)) = arena(0xB17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (16u16, 16u16)),
        ("GAPOWR", (20, 16)),
        ("GAPILE", (24, 16)),
        ("GATECH", (28, 16)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("{name}"));
    }
    for (name, cell) in [
        ("ENGINEER", (10u16, 24u16)),
        ("ENGINEER", (11, 24)),
        ("ADOG", (12, 24)),
        ("ADOG", (13, 24)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("{name}"));
    }

    let census = ledger(&rules, &sim, owner);
    assert_eq!(
        census
            .units
            .iter()
            .filter(|unit| unit.traits.engineer)
            .count(),
        ENGINEER_WANT,
        "both engineers"
    );
    assert_eq!(
        census.units.iter().filter(|unit| unit.traits.scout).count(),
        DOG_WANT,
        "both dogs"
    );
    assert_eq!(
        census.units.iter().filter(|unit| unit.traits.spy).count(),
        0,
        "no spy yet"
    );

    let obs = Observation::new(&sim, owner);
    let (ty, _) = tool(&rules, &obs, &census, 100_000, &EngineerLedger::default(), true,
        false, false)
        .expect("the infantry line still has a tool to make");
    assert!(ty.agent, "the tool is a spy, not {}", ty.id);
}

/// A wallet holding one line tank's price starts the war factory.
///
/// Both numbers used to be the heavy unit's: the ceiling answered "cheap
/// only" under 1,200 and the line waited for 2,000, so the wallet the tank
/// needed was spent on soldiers a barracks-length earlier and never got
/// there. The measured match is an army of infantry and dogs, no tank at
/// all, and a bank that grew while nothing bought vehicles with it.
#[test]
fn a_wallet_holding_one_tank_starts_the_war_factory() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (16u16, 16u16)),
        ("GAPILE", (20, 16)),
        ("GAWEAP", (24, 16)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("{name}"));
    }
    sim.houses
        .get_mut(&owner)
        .expect("the house")
        .economy_mut()
        .set_credits_for_test(800);

    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    // The trucks are not this test's question, and a house short of them
    // is asked for another one before anything else.
    brain.census.harvesters = 2;
    brain.census.refineries = 1;
    let obs = Observation::new(&sim, owner);
    let mut out = Outbox::default();
    let budget = Budget {
        committed: 0,
        free: obs.credits(),
        income: None,
    };
    assert_eq!(budget.free, 800, "one line tank's price, not a heavy one's");
    fill_lines(&mut brain, &rules, &obs, &budget, &mut out);

    let queued: Vec<&str> = out
        .intents
        .iter()
        .filter_map(|intent| match intent {
            Intent::QueueProduction { type_id } => Some(sim.interner().resolve(*type_id)),
            _ => None,
        })
        .collect();
    assert!(
        queued.iter().any(|name| rules
            .object(name)
            .is_some_and(|ty| ty.category == ObjectCategory::Vehicle)),
        "the war factory has something it can pay for: {queued:?}"
    );
}

/// The infantry ceiling does not depend on the wallet already reaching a
/// tank.
///
/// A soldier costs a tenth of a tank, so a barracks willing to spend 200
/// while the tank costs 700 keeps the wallet under 700 forever. The ceiling
/// exists to make the wallet reach the vehicle, and gating it on the wallet
/// already holding a vehicle's price means it never fires: measured on
/// Arena.mmx seed 0x5EED at 24000 ticks, `roster=[E1:48, MGTK:8,
/// CAOILD:6]` — 48 riflemen, no tanks, with a war factory standing.
///
/// This pins the predicate itself rather than a budget, because the bug was
/// the conjunction, not the numbers.
#[test]
fn the_infantry_ceiling_does_not_wait_for_a_tank_the_wallet_can_never_reach() {
    let mut census = Census::default();
    // Sixty fighters, fifty of them infantry: past the 55% ceiling.
    census.fighters = 60;
    census.tiers[Slot::Infantry.index()] = [50, 0, 0];
    assert!(
        infantry_above_ceiling(&census),
        "50 of 60 is over the ceiling whatever the wallet holds"
    );
    // The floor is the other side of the same reading, and it must not
    // also be permanently true: an army past the ceiling is not short.
    assert!(!infantry_below_floor(&census));
}

/// V11: a stable tier quota should periodically pay for unlocked heavy
/// combat types, but never build *only* the expensive tier.
#[test]
fn unlocked_advanced_units_receive_a_bounded_share() {
    assert!(!advanced_due(0, 0));
    assert!(!advanced_due(4, 0));
    assert!(advanced_due(5, 0));
    assert!(!advanced_due(5, 1));
    assert!(advanced_due(10, 1));
    assert!(!advanced_due(10, 2));
    assert!(advanced_due(16, 3));
}

/// Existing free engineers may handle capture while a distinct real
/// infiltration opportunity competes for the single infantry queue.
#[test]
fn spy_and_engineer_are_distinct_purchases_not_alternative_capture_clicks(){
    let engineer_purchase=Some(1u8);
    let spy_purchase=Some(2u8);
    assert_eq!(choose_specialist_purchase(engineer_purchase,spy_purchase,true),Some(2));
    assert_eq!(choose_specialist_purchase(engineer_purchase,spy_purchase,false),Some(1));
    assert_eq!(choose_specialist_purchase(engineer_purchase,None::<u8>,true),Some(1));
    assert_eq!(choose_specialist_purchase(None::<u8>,spy_purchase,false),Some(2));
}

/// A failed engineer rush cannot keep a separate spy expedition idle.
#[test]
fn spy_purchase_cooldown_is_not_engineer_failure_debt() {
    let mut brain = AssistBrain::new(42);
    for _ in 0..ENGINEER_WASTE_PATIENCE + 1 {
        brain.engineers.note_bought(100);
    }
    brain.engineers.observe_outcomes(100, 0);
    assert!(!brain.engineers.may_buy(100));
    assert_eq!(brain.next_spy_purchase, 0);
    brain.next_spy_purchase = 100 + 900;
    assert!(!brain.engineers.may_buy(100));
    assert!(1_000 >= brain.next_spy_purchase);
}

/// The engineer line stops buying when its errands are not landing.
///
/// An engineer is consumed by success and by failure alike, so the live
/// count drops to zero after every capture and asks for a replacement the
/// match has already paid for. The ledger is the ratio that separates the
/// two, and this pins both halves: a house that keeps taking buildings
/// keeps buying, and one that spends four engineers per building stops.
#[test]
fn the_engineer_ledger_stops_a_line_whose_errands_are_not_landing() {
    let mut ledger = EngineerLedger::default();
    // Nothing bought: the first engineer is the one that opens the line.
    assert!(ledger.may_buy(0));

    // Two taken, then two bought: a good rate, so it keeps buying. The
    // order matters and is the real one — a capture lands before the house
    // knows it may replace the engineer it spent.
    ledger.note_captured();
    ledger.note_captured();
    ledger.note_bought(0);
    ledger.note_bought(0);
    assert!(
        ledger.may_buy(0),
        "two engineers for two buildings is the line working"
    );

    // Eight more bought and none taken: ten bought against two taken
    // passes four per building, so it goes quiet. The boundary is the
    // patience itself, so it is pinned rather than guessed at.
    let mut sunk = ledger;
    for _ in 0..(ENGINEER_WASTE_PATIENCE as usize * 2) {
        sunk.note_bought(0);
    }
    assert_eq!(sunk.bought, 2 + ENGINEER_WASTE_PATIENCE * 2);
    assert_eq!(sunk.captured, 2);
    sunk.observe_outcomes(0, 0);
    assert!(
        !sunk.may_buy(0),
        "ten bought for two taken is 狂造工程师拖垮经济"
    );
    // And quiet is a window, not a death sentence: the front moves.
    assert!(sunk.may_buy(ENGINEER_QUIET_FRAMES));
}

#[test]
fn u19_proposed_engineer_is_not_a_failed_purchase(){
    let mut ledger=EngineerLedger::default();
    let id=InternedId::from_index(1);
    assert!(ledger.propose(id,10));
    assert_eq!(ledger.bought,0);
    assert!(!ledger.may_buy(11));
    assert!(!ledger.refuse_proposal(id,9));
    assert!(ledger.refuse_proposal(id,10));
    assert_eq!(ledger.bought,0);
    assert!(ledger.propose(id,20));
    ledger.settle_proposal(true);
    assert_eq!(ledger.bought,1);
    assert!(ledger.proposed.is_none());
}

#[test]
fn engineers_still_walking_to_capturable_buildings_are_not_failed_purchases() {
    let mut ledger = EngineerLedger::default();
    for _ in 0..5 { ledger.note_bought(10); }
    ledger.observe_outcomes(10, 5);
    assert!(ledger.may_buy(10));
    ledger.observe_outcomes(20, 1);
    assert!(!ledger.may_buy(20));
    assert!(ledger.may_buy(20 + ENGINEER_QUIET_FRAMES));
}

/// A rich side with eight riflemen and a balanced army must save its
/// barracks cycle for high-value technology, not wait until 50 infantry
/// have accumulated to enforce the original broad percentage ceiling.
#[test]
fn rich_mixed_armies_stop_mass_rifleman_recruitment() {
    assert!(!rich_infantry_saturated(7, 10));
    assert!(rich_infantry_saturated(8, 20));
    assert!(!rich_infantry_saturated(8, 30));
    assert!(rich_infantry_saturated(50, 60));
}

/// With fifty infantry and only ten tanks, wealth must fund armoured
/// capacity instead of allowing even more cheap riflemen. Earlier policy
/// ignored its ratio ceiling at 100K; that drowned the armoured line.
#[test]
fn a_rich_wallet_holds_excess_infantry_until_armour_catches_up() {
    let Some((mut sim, rules)) = arena(0xA17) else {
        return;
    };
    let owner = sim.interner.intern("Americans");
    for (name, cell) in [
        ("GACNST", (16u16, 16u16)),
        ("GAPOWR", (12, 16)),
        ("GAPILE", (20, 16)),
        ("GAWEAP", (24, 16)),
    ] {
        sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
            .unwrap_or_else(|| panic!("{name}"));
    }
    // Fifty of sixty fighters are infantry: past the 55% ceiling. Built as
    // a ledger rather than as 50 objects: what the ceiling reads is
    // `census.tiers`, and spawning that many soldiers is a fixture the map
    // does not have room for.
    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    brain.census.fighters = 60;
    brain.census.tiers[Slot::Infantry.index()] = [50, 0, 0];
    brain.census.tiers[Slot::Vehicle.index()] = [10, 0, 0];
    assert!(infantry_above_ceiling(&brain.census), "past the ceiling");

    let obs = Observation::new(&sim, owner);
    let floor = crate::sim::strategy::assist::economy::line_vehicle_floor(&rules, &obs).expect("the side has a line vehicle");
    let queued = |sim: &Simulation, out: &Outbox| -> Vec<String> {
        out.intents
            .iter()
            .filter_map(|intent| match intent {
                Intent::QueueProduction { type_id } => {
                    Some(sim.interner().resolve(*type_id).to_string())
                }
                _ => None,
            })
            .collect()
    };

    // Ordinariness: a wallet that cannot buy several vehicles still holds.
    let ordinary = Budget {
        committed: 0,
        free: floor,
        income: None,
    };
    let mut out = Outbox::default();
    fill_lines(&mut brain, &rules, &obs, &ordinary, &mut out);
    let ordinary_queued = queued(&sim, &out);
    assert!(
        ordinary_queued.iter().all(
            |name| rules.object(name).expect("a type").category != ObjectCategory::Infantry
        ),
        "a wallet of one vehicle's price still saves: {ordinary_queued:?}"
    );

    // Riches: enough to buy many tanks, but not permission to flood
    // a force that is already 83% infantry.
    let mut brain = AssistBrain::new(0xA17);
    brain.census = ledger(&rules, &sim, owner);
    brain.census.fighters = 60;
    brain.census.tiers[Slot::Infantry.index()] = [50, 0, 0];
    brain.census.tiers[Slot::Vehicle.index()] = [10, 0, 0];
    let mut out = Outbox::default();
    let rich = Budget {
        committed: 0,
        free: floor.saturating_mul(RICH_VEHICLES),
        income: None,
    };
    fill_lines(&mut brain, &rules, &obs, &rich, &mut out);
    let rich_queued = queued(&sim, &out);
    assert!(
        rich_queued.iter().all(
            |name| rules.object(name).expect("a type").category != ObjectCategory::Infantry
                || rules.object(name).is_some_and(|ty| {
                    super::census::Traits::of(&rules, ty).engineer
                        || super::census::Traits::of(&rules, ty).spy
                })
        ),
        "rich money should not buy more riflemen before tanks: {rich_queued:?}"
    );
}
