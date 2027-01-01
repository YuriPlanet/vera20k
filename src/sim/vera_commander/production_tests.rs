//! `SaveForBest=` and `FerryWalkers=`: what the factories build once money
//! runs short.

use super::*;
use crate::rules::object_type::ObjectCategory;
use crate::rules::vera_ai::AiProfile;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::commander_state::CommanderState;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::vera_commander::{Dice, model, think, view};

/// A war factory, a barracks and a naval yard; a weak cheap tank, a strong
/// dear one, a weak cheap boat, a hover tank, a flier, a ship that shells
/// from far, and riflemen.
fn arena(credits: i32) -> (RuleSet, Simulation, InternedId) {
    arena_with(credits, "")
}

/// [`arena`] with `extra` rules merged over it.
fn arena_with(credits: i32, extra: &str) -> (RuleSet, Simulation, InternedId) {
    let mut ini = clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n1=SA\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SA]\nVerses=100%,100%,100%,100%,100%,0%,100%,100%,100%,100%,100%\n\
         [SHELL]\nAG=yes\n\
         [PeaGun]\nDamage=5\nROF=60\nRange=4\nWarhead=AP\nProjectile=SHELL\n\
         [BigGun]\nDamage=400\nROF=40\nRange=6\nWarhead=AP\nProjectile=SHELL\n\
         [Rifle]\nDamage=200\nROF=20\nRange=5\nWarhead=SA\nProjectile=SHELL\n\
         [Cannon]\nDamage=150\nROF=60\nRange=14\nWarhead=AP\nProjectile=SHELL\n\
         [VehicleTypes]\n0=CHEAP\n1=GOOD\n2=BOAT\n3=HOVER\n4=FLYER\n5=SHELLER\n\
         [CHEAP]\nStrength=100\nCost=600\nSpeed=6\nSize=3\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAWEAP\nPrimary=PeaGun\n\
         [GOOD]\nStrength=1000\nArmor=heavy\nSight=8\nCost=2000\nSpeed=6\nSize=3\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAWEAP\nPrimary=BigGun\n\
         [BOAT]\nStrength=100\nCost=500\nSpeed=6\nNaval=yes\nMovementZone=Water\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAYARD\nPrimary=PeaGun\n\
         [HOVER]\nStrength=300\nCost=700\nSpeed=6\nSize=3\nMovementZone=AmphibiousCrusher\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAWEAP\nPrimary=PeaGun\n\
         [FLYER]\nStrength=300\nCost=1500\nSpeed=8\nJumpJet=yes\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAWEAP\nPrimary=PeaGun\n\
         [SHELLER]\nStrength=600\nCost=2000\nSpeed=5\nNaval=yes\nMovementZone=Water\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAYARD\nPrimary=Cannon\n\
         [InfantryTypes]\n0=E1\n\
         [E1]\nStrength=125\nCost=200\nSpeed=4\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAPILE\nPrimary=Rifle\n\
         [BuildingTypes]\n0=GAWEAP\n1=GAPILE\n2=GAYARD\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nFactory=UnitType\nTechLevel=1\nOwner=Americans,Russians\n\
         [GAPILE]\nStrength=600\nCost=500\nFactory=InfantryType\nTechLevel=1\nOwner=Americans,Russians\n\
         [GAYARD]\nStrength=1000\nCost=1000\nNaval=yes\nFactory=UnitType\nTechLevel=1\nOwner=Americans,Russians\n",
    );
    ini.merge(&crate::rules::ini_parser::IniFile::from_str(extra));
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = rival_arena(&rules, 31);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(credits);
    }
    (rules, sim, owner)
}

fn index(rules: &RuleSet, category: ObjectCategory, name: &str) -> i32 {
    rules.type_array_index(category, name).unwrap()
}

/// The enemy army of `count` of `name`, as the factories plan against it.
fn enemy(sim: &Simulation, profiles: &Profiles, name: &str, count: i32) -> Force {
    let type_id = sim.interner().get(name).unwrap();
    let profile = profiles.get(type_id).unwrap();
    let mut force = Force::default();
    for _ in 0..count {
        force.add(type_id, profile, profile.hp);
    }
    force
}

#[test]
fn kept_for_best_drops_only_choices_under_the_share_of_the_best() {
    assert!(kept_for_best(1000, 500, 50));
    assert!(!kept_for_best(1000, 499, 50));
    assert!(kept_for_best(1000, 1000, 100));
    assert!(!kept_for_best(1000, 999, 100));
    // Off, or with nothing worth anything, it keeps every choice.
    assert!(kept_for_best(1000, 1, 0));
    assert!(kept_for_best(0, -5, 50));
}

#[test]
fn infantry_outranks_only_with_a_best_worth_as_much_as_both_factories() {
    assert!(infantry_outranks(500, 500, 100));
    assert!(infantry_outranks(500, 100, 500));
    assert!(!infantry_outranks(499, 500, 100));
    assert!(!infantry_outranks(499, 100, 500));
    assert!(infantry_outranks(1, 0, 0));
    assert!(!infantry_outranks(0, 0, 0));
}

#[test]
fn an_island_plan_pairs_the_control_center_with_a_buildable_amphibious_tank() {
    let (rules, mut sim, owner) = arena_with(1100,
        "[BuildingTypes]\n3=YARD\n4=GAROBO\n5=LOCK\n6=CONTROL\n7=LAB\n8=BAD\n9=UNPLANNED\n\
         [YARD]\nStrength=900\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\nOwner=Russians\n\
         [GAROBO]\nStrength=600\nCost=1\nTechLevel=1\nOwner=Russians\nPowersUnit=ROBO\n\
         [LOCK]\nStrength=600\nCost=1\nTechLevel=1\nOwner=Russians\nPowersUnit=LOCKED\n\
         [BAD]\nStrength=600\nCost=1\nTechLevel=1\nOwner=Russians\nPowersUnit=OTHER\n\
         [UNPLANNED]\nStrength=600\nCost=1\nTechLevel=1\nOwner=Russians\nPowersUnit=RESERVE\nAIBuildThis=no\n\
         [RESERVE]\nStrength=180\nSpeed=5\nPoweredUnit=yes\nMovementZone=Amphibious\nPrimary=BigGun\nCost=1\nTechLevel=1\nOwner=Russians\nPrerequisite=UNPLANNED\n\
         [CONTROL]\nStrength=600\nCost=600\nTechLevel=1\nOwner=Russians\nPowersUnit=skimmer\n\
         [VehicleTypes]\n6=ROBO\n7=LOCKED\n8=SKIMMER\n9=OTHER\n10=RESERVE\n\
         [ROBO]\nStrength=180\nSpeed=5\nPoweredUnit=yes\nPrimary=BigGun\nCost=1\nTechLevel=1\nOwner=Russians\nPrerequisite=GAROBO\n\
         [LOCKED]\nStrength=180\nSpeed=5\nPoweredUnit=yes\nMovementZone=Amphibious\nPrimary=BigGun\nCost=1\nTechLevel=1\nOwner=Russians\nPrerequisite=LOCK,LAB\n\
         [OTHER]\nStrength=180\nSpeed=5\nPoweredUnit=yes\nMovementZone=Amphibious\nPrimary=BigGun\nCost=1\nTechLevel=1\nOwner=Russians\nForbiddenHouses=Russians\nPrerequisite=BAD\n\
         [SKIMMER]\nStrength=180\nSpeed=10\nPoweredUnit=yes\nMovementZone=AmphibiousDestroyer\nPrimary=PeaGun\nCost=600\nTechLevel=1\nOwner=Russians\nPrerequisite=GAWEAP,CONTROL\n",
    );
    let profiles = Profiles::new(sim.interner(), &rules);
    let vehicle = |name| index(&rules, ObjectCategory::Vehicle, name);
    let skimmer = vehicle("SKIMMER");
    let purchase = |sim: &Simulation, land_reach, reserve| {
        let view = View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        let factories = Factories::of(&view, &profiles, &rules, sim);
        let situation = Situation {
            enemy_static: enemy(sim, &profiles, "GAWEAP", 1),
            land_reach, building_reserve: reserve, ..Default::default()
        };
        let tuning = BrainTuning { next_gen: true, ..Default::default() };
        let plan = plan(sim, &rules, &view, &profiles, &factories, &situation, &tuning).0;
        for decoy in ["ROBO", "LOCKED", "OTHER", "RESERVE"] {
            assert!(!plan.unit.contains(&vehicle(decoy)), "{decoy}");
        }
        plan
    };
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules).unwrap();
    sim.spawn_object("YARD", "Russians", 10, 6, 0, &rules).unwrap();
    for name in ["GAROBO", "LOCK", "BAD", "CONTROL"] {
        crate::sim::commander_bridge::fixtures::insert_base_plan_node(
            sim.houses_mut_for_test().get_mut(&owner).unwrap(), 0,
            crate::sim::base_plan::BasePlanNode {
                type_or_control: rules.building_type_index(name).unwrap(),
                packed_cell: 0, filled: false, retry_count: 0,
            },
        );
    }
    assert!(!purchase(&sim, false, 0).unit.contains(&skimmer));
    sim.houses_mut_for_test().get_mut(&owner).unwrap().economy_mut().add_credits(100);
    assert!(!purchase(&sim, true, 0).unit.contains(&skimmer));
    let waiting = purchase(&sim, false, 0);
    assert_eq!(waiting.unit.last(), Some(&skimmer));
    assert_eq!(waiting.lead[0], 0);
    sim.spawn_object("CONTROL", "Russians", 15, 6, 0, &rules).unwrap();
    assert_eq!(purchase(&sim, false, 1000).lead[0], 0);
    let ready = purchase(&sim, false, 0);
    assert_eq!(ready.unit.first(), Some(&skimmer));
    assert_eq!(ready.lead[0], 1);
    sim.spawn_object("SKIMMER", "Russians", 17, 6, 0, &rules).unwrap();
    assert_eq!(purchase(&sim, false, 0).lead[0], 0);
}

#[test]
fn waits_for_ferry_leaves_out_only_swimmers_and_only_when_on() {
    let (rules, sim, _) = arena(0);
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let profile = |name: &str| profiles.get(sim.interner().get(name).unwrap()).unwrap();
    assert!(waits_for_ferry(profile("GOOD"), true));
    assert!(waits_for_ferry(profile("E1"), true));
    assert!(!waits_for_ferry(profile("HOVER"), true));
    assert!(waits_for_ferry(profile("HOVER"), false));
}

/// With 700 credits, the war factory could pay for the weak cheap tank now
/// but not the strong dear one. Off, the plan keeps the cheap tank as the
/// fallback the factory takes; with `SaveForBest=`, the plan leaves it out so
/// the factory waits for the money; the naval yard sharing the war factory's
/// choice waits as well. Not while it defends its base.
#[test]
fn save_for_best_has_the_factory_wait_for_the_best_it_cannot_pay_for_yet() {
    let (rules, mut sim, owner) = arena(700);
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("GAYARD", "Russians", 12, 6, 0, &rules)
        .unwrap();
    for i in 0..4 {
        sim.spawn_object("GOOD", "Russians", 6 + i, 12, 0, &rules)
            .unwrap();
    }
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = Factories::of(&view, &profiles, &rules, &sim);
    assert_eq!((factories.war_factories, factories.naval_yards), (1, 1));
    let enemy_units = enemy(&sim, &profiles, "GOOD", 8);
    let mut situation = Situation {
        land_reach: true,
        naval_reach: true,
        enemy: enemy_units.clone(),
        enemy_units,
        ..Situation::default()
    };
    let hover = index(&rules, ObjectCategory::Vehicle, "HOVER");
    let good = index(&rules, ObjectCategory::Vehicle, "GOOD");
    let boat = index(&rules, ObjectCategory::Vehicle, "BOAT");
    let off = BrainTuning::default();
    let on = BrainTuning {
        save_for_best: 50,
        ..BrainTuning::default()
    };

    let (planned, notes) = plan(&sim, &rules, &view, &profiles, &factories, &situation, &off);
    assert_eq!(planned.unit.first(), Some(&good), "{notes:?}");
    assert!(
        planned.unit.contains(&hover),
        "off: a weaker tank stays the fallback: {notes:?}"
    );
    assert!(
        planned.naval.contains(&boat),
        "off: the boat stays the fallback"
    );

    let (planned, notes) = plan(&sim, &rules, &view, &profiles, &factories, &situation, &on);
    assert_eq!(
        planned.unit,
        vec![good],
        "on: only the best, its factory waits: {notes:?}"
    );
    assert!(
        planned.naval.is_empty(),
        "on: the shared naval yard waits too"
    );

    situation.approach = Approach::Defend;
    let (planned, _) = plan(&sim, &rules, &view, &profiles, &factories, &situation, &on);
    assert!(
        planned.unit.contains(&hover),
        "defending its base it takes what it can pay for"
    );
}

/// With NPatch the war factory and the naval yard each have a queue of their
/// own: the naval yard does not wait for the war factory's best.
#[test]
fn save_for_best_keeps_the_naval_yard_building_with_queues_of_its_own() {
    let (rules, mut sim, owner) = arena_with(700, "[General]\nNPatch=yes\n");
    assert!(rules.npatch());
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("GAYARD", "Russians", 12, 6, 0, &rules)
        .unwrap();
    for i in 0..4 {
        sim.spawn_object("GOOD", "Russians", 6 + i, 12, 0, &rules)
            .unwrap();
    }
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = Factories::of(&view, &profiles, &rules, &sim);
    let enemy_units = enemy(&sim, &profiles, "GOOD", 8);
    let situation = Situation {
        land_reach: true,
        naval_reach: true,
        enemy: enemy_units.clone(),
        enemy_units,
        ..Situation::default()
    };
    let good = index(&rules, ObjectCategory::Vehicle, "GOOD");
    let on = BrainTuning {
        save_for_best: 50,
        ..BrainTuning::default()
    };
    let (planned, notes) = plan(&sim, &rules, &view, &profiles, &factories, &situation, &on);
    assert_eq!(planned.unit, vec![good], "{notes:?}");
    assert!(
        !planned.naval.is_empty(),
        "its own queue: the naval yard builds: {notes:?}"
    );
}

/// With 700 credits, below `InfantryCredits=`, the barracks waits beside a
/// war factory. With `SaveForBest=`, riflemen worth more per credit than
/// anything the war factory can build do not wait; riflemen worth less still
/// do.
#[test]
fn save_for_best_lets_the_barracks_build_when_its_best_is_the_best() {
    let (rules, mut sim, owner) = arena(700);
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("GAPILE", "Russians", 12, 6, 0, &rules)
        .unwrap();
    for i in 0..4 {
        sim.spawn_object("CHEAP", "Russians", 6 + i, 12, 0, &rules)
            .unwrap();
    }
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = Factories::of(&view, &profiles, &rules, &sim);
    let enemy_units = enemy(&sim, &profiles, "CHEAP", 12);
    let situation = Situation {
        land_reach: true,
        enemy: enemy_units.clone(),
        enemy_units,
        ..Situation::default()
    };
    let e1 = index(&rules, ObjectCategory::Infantry, "E1");
    let off = BrainTuning::default();
    let on = BrainTuning {
        save_for_best: 50,
        ..BrainTuning::default()
    };
    let (plan_off, notes_off) = plan(&sim, &rules, &view, &profiles, &factories, &situation, &off);
    assert!(
        plan_off.infantry.is_empty(),
        "off: the barracks waits: {notes_off:?}"
    );
    let (plan_on, notes_on) = plan(&sim, &rules, &view, &profiles, &factories, &situation, &on);
    assert_eq!(plan_on.infantry.first(), Some(&e1), "{notes_on:?}");
    // Defending its base, the barracks waits for its money as off.
    let defend = Situation {
        approach: Approach::Defend,
        ..situation
    };
    let (defend_off, _) = plan(&sim, &rules, &view, &profiles, &factories, &defend, &off);
    let (defend_on, notes_defend) = plan(&sim, &rules, &view, &profiles, &factories, &defend, &on);
    assert!(defend_off.infantry.is_empty());
    assert!(
        defend_on.infantry.is_empty(),
        "defending: the barracks waits: {notes_defend:?}"
    );

    // Against an enemy the riflemen hardly scratch, the dear tank is worth
    // more: the barracks waits again.
    let armor = enemy(&sim, &profiles, "GOOD", 6);
    let situation = Situation {
        land_reach: true,
        enemy: armor.clone(),
        enemy_units: armor,
        ..Situation::default()
    };
    let (plan_armor, notes_armor) =
        plan(&sim, &rules, &view, &profiles, &factories, &situation, &on);
    assert!(
        plan_armor.infantry.is_empty(),
        "riflemen worth less than the best tank still wait: {notes_armor:?}"
    );
    // Seats of flying transports waiting at home are still filled, as off.
    let seats = Situation {
        lift_seats: 4,
        ..situation
    };
    let (seats_off, _) = plan(&sim, &rules, &view, &profiles, &factories, &seats, &off);
    let (seats_on, notes_seats) = plan(&sim, &rules, &view, &profiles, &factories, &seats, &on);
    assert_eq!(seats_off.infantry, vec![e1]);
    assert_eq!(seats_on.infantry, vec![e1], "{notes_seats:?}");
}

/// An island base: its land army reaches no enemy, and its transports carry
/// it. Hover tanks at home cross by themselves; off, they count as waiting
/// for the transports, the transports seem too few, and the plan builds no
/// more tanks that need them. With `FerryWalkers=`, only the tanks that need
/// the transports count.
#[test]
fn ferry_walkers_counts_only_what_waits_for_the_transports() {
    let (rules, mut sim, owner) = arena(5000);
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("GAYARD", "Russians", 12, 6, 0, &rules)
        .unwrap();
    for i in 0..10 {
        sim.spawn_object("HOVER", "Russians", 4 + i, 10, 0, &rules)
            .unwrap();
    }
    for i in 0..2 {
        sim.spawn_object("GOOD", "Russians", 4 + i, 12, 0, &rules)
            .unwrap();
    }
    sim.spawn_object("GAWEAP", "Americans", 28, 28, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let good = index(&rules, ObjectCategory::Vehicle, "GOOD");
    let hover = index(&rules, ObjectCategory::Vehicle, "HOVER");
    let run = |tuning: &BrainTuning| {
        let mut state = CommanderState::default();
        // Settle where the enemy base is, then say it lies over the water.
        let _ = think(
            &sim,
            &rules,
            &profiles,
            tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        state.army.land_reach = Some(false);
        let _ = think(
            &sim,
            &rules,
            &profiles,
            tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        state
    };
    let off = run(&BrainTuning::default());
    assert_eq!(off.army.land_reach, Some(false));
    assert!(off.plan.unit.contains(&hover), "{:?}", off.plan);
    assert!(
        !off.plan.unit.contains(&good),
        "off: the hover tanks fill the transports' count: {:?}",
        off.plan
    );
    let on = run(&BrainTuning {
        ferry_walkers: true,
        ..BrainTuning::default()
    });
    assert_eq!(on.army.land_reach, Some(false));
    assert!(
        on.plan.unit.contains(&good),
        "on: two tanks wait for the transports, not too many: {:?}",
        on.plan
    );
}

#[test]
fn save_for_best_disables_without_active_income_and_relaxes_after_bounded_wait() {
    let (rules, mut sim, owner) = arena(700);
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules)
        .unwrap();
    sim.spawn_object("GAYARD", "Russians", 12, 6, 0, &rules)
        .unwrap();
    for i in 0..4 {
        sim.spawn_object("GOOD", "Russians", 6 + i, 12, 0, &rules)
            .unwrap();
    }
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = Factories::of(&view, &profiles, &rules, &sim);
    let enemy_units = enemy(&sim, &profiles, "GOOD", 8);
    let hover = index(&rules, ObjectCategory::Vehicle, "HOVER");
    let boat = index(&rules, ObjectCategory::Vehicle, "BOAT");
    let on = BrainTuning {
        save_for_best: 50,
        ..BrainTuning::default()
    };

    // 1. Depleted/island map (!income_active): SaveForBest disables immediately
    // so War Factory and Naval Yard spend remaining credits on affordable units.
    let no_income = Situation {
        land_reach: true,
        naval_reach: true,
        enemy: enemy_units.clone(),
        enemy_units: enemy_units.clone(),
        income_inactive: true,
        ..Situation::default()
    };
    let (planned, notes) = plan(&sim, &rules, &view, &profiles, &factories, &no_income, &on);
    assert!(
        planned.unit.contains(&hover),
        "without active income, War Factory must not starve waiting for GOOD: {notes:?}"
    );
    assert!(
        planned.naval.contains(&boat),
        "without active income, Naval Yard must not starve either: {notes:?}"
    );

    // 2. Bounded-wait relaxation under trickle income / credit drain: once
    // save_relaxed is active and no kept-for-best unit is affordable with 700
    // credits, fallback units are restored instead of stalling forever.
    let relaxed = Situation {
        land_reach: true,
        naval_reach: true,
        enemy: enemy_units.clone(),
        enemy_units,
        save_relaxed: true,
        ..Situation::default()
    };
    let (planned, notes) = plan(&sim, &rules, &view, &profiles, &factories, &relaxed, &on);
    assert!(
        planned.unit.contains(&hover),
        "after bounded wait with unaffordable best, War Factory must keep fallback: {notes:?}"
    );
    assert!(
        planned.naval.contains(&boat),
        "after bounded wait with unaffordable best, Naval Yard must not be truncated: {notes:?}"
    );

    // 3. With 4+ buildable War Factory units where the top 3 scored units all
    // cost more than available credits (600), both income_inactive and
    // save_relaxed must still retain the affordable 4th+ unit (CHEAP, $600)
    // instead of truncating at limit = 3.
    let (rules4, mut sim4, owner4) = arena_with(
        600,
        "[VehicleTypes]\n6=MID\n\
         [MID]\nStrength=900\nArmor=heavy\nSight=8\nCost=1800\nSpeed=6\nSize=3\nTechLevel=1\n\
         Owner=Americans,Russians\nPrerequisite=GAWEAP\nPrimary=BigGun\n",
    );
    sim4.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules4)
        .unwrap();
    let profiles4 = model::Profiles::new(sim4.interner(), &rules4);
    let view4 = view::View::read(&sim4, &rules4, &profiles4, owner4, false, false).unwrap();
    let factories4 = Factories::of(&view4, &profiles4, &rules4, &sim4);
    let enemy4 = enemy(&sim4, &profiles4, "GOOD", 8);
    let cheap4 = index(&rules4, ObjectCategory::Vehicle, "CHEAP");

    let no_income4 = Situation {
        land_reach: true,
        enemy: enemy4.clone(),
        enemy_units: enemy4.clone(),
        income_inactive: true,
        ..Situation::default()
    };
    let (planned4, notes4) = plan(
        &sim4,
        &rules4,
        &view4,
        &profiles4,
        &factories4,
        &no_income4,
        &on,
    );
    assert!(
        planned4.unit.contains(&cheap4),
        "income_inactive must keep affordable 4th+ fallback unit CHEAP: {notes4:?}"
    );

    let relaxed4 = Situation {
        land_reach: true,
        enemy: enemy4.clone(),
        enemy_units: enemy4,
        save_relaxed: true,
        ..Situation::default()
    };
    let (planned4_rel, notes4_rel) = plan(
        &sim4,
        &rules4,
        &view4,
        &profiles4,
        &factories4,
        &relaxed4,
        &on,
    );
    assert!(
        planned4_rel.unit.contains(&cheap4),
        "save_relaxed must keep affordable 4th+ fallback unit CHEAP: {notes4_rel:?}"
    );
}

#[test]
fn a_bombardment_ship_and_a_picket_do_not_replace_surface_hunters() {
    let (rules, mut sim, owner) = arena_with(10000,
        "[VehicleTypes]\n6=CLOSE\n7=PICKET\n[CLOSE]\nStrength=500\nCost=650\nSpeed=8\nNaval=yes\nMovementZone=Water\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAYARD\nPrimary=Bite\n[Bite]\nDamage=20\nROF=30\nRange=1\nWarhead=AP\nProjectile=SHELL\n[PICKET]\nStrength=500\nCost=500\nSpeed=6\nNaval=yes\nMovementZone=Water\nPrimary=PeaGun\nSecondary=Flak\n[Flak]\nDamage=20\nROF=30\nRange=8\nWarhead=AP\nProjectile=AA\n[AA]\nAG=no\nAA=yes\n");
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules).unwrap();
    sim.spawn_object("GAYARD", "Russians", 12, 6, 0, &rules).unwrap();
    sim.spawn_object("SHELLER", "Russians", 12, 12, 0, &rules).unwrap();
    sim.spawn_object("PICKET", "Russians", 14, 12, 0, &rules).unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning {next_gen:true,..Default::default()};
    let decide = |sim:&mut Simulation| {
        crate::sim::arena_fixture::flood(sim,&rules,32,(0..32).flat_map(|y|(10..32).map(move |x|(x,y))));
        let mut view = view::View::read(sim,&rules,&profiles,owner,false,false).unwrap();
        view.seen.push(view::Seen{id:100,owner:sim.interner().get("Americans").unwrap(),
            type_id:sim.interner().get("SHELLER").unwrap(),kind:Kind::Naval,cell:(19,8),
            hp:600,on_bridge:false,cargo:vec![],invulnerable:false});
        let factories = Factories::of(&view,&profiles,&rules,sim);
        let situation = Situation {naval_reach:true, ..Default::default()};
        plan(sim,&rules,&view,&profiles,&factories,&situation,&tuning).0.naval[0]
    };
    assert_eq!(decide(&mut sim),index(&rules,ObjectCategory::Vehicle,"BOAT"));
    crate::sim::arena_fixture::flat_ground(&mut sim,&rules);
    sim.spawn_object("BOAT","Russians",17,14,0,&rules).unwrap();
    assert_eq!(decide(&mut sim),index(&rules,ObjectCategory::Vehicle,"CLOSE"));
}

#[test]
fn a_contested_coast_can_put_a_patrol_before_an_optional_ferry() {
    let (rules, mut sim, owner) = arena_with(2500,
        "[BOAT]\nNavalTargeting=2\n[VehicleTypes]\n6=PATROL\n7=LIFT\n\
         [PATROL]\nStrength=100\nCost=500\nSpeed=6\nNaval=yes\nMovementZone=Water\nSpeedType=Float\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAYARD\nPrimary=PeaGun\n\
         [LIFT]\nStrength=200\nCost=600\nSpeed=6\nNaval=yes\nPassengers=6\nSizeLimit=6\nMovementZone=AmphibiousCrusher\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAYARD\n"
    );
    // A pair of submarine-only craft does not cover surface vessels.
    for x in [13, 14] {
        sim.spawn_object("BOAT", "Russians", x, 16, 0, &rules).unwrap();
    }
    crate::sim::arena_fixture::flood(&mut sim, &rules, 32,
        (0..32).flat_map(|y| (12..18).map(move |x| (x,y))));
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules).unwrap();
    sim.spawn_object("GAYARD", "Russians", 13, 10, 0, &rules).unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let mut view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let tuning = BrainTuning { smart_macro: true, next_gen: true, ..Default::default() };
    let foe = enemy(&sim, &profiles, "GOOD", 8);
    let mut s = Situation {
        land_reach: true, naval_reach: true, transports_wanted: 1,
        enemy: foe.clone(), enemy_units: foe, ..Default::default()
    };
    let first = |v: &view::View, situation: &Situation| {
        let factories = Factories::of(v, &profiles, &rules, &sim);
        let p = plan(&sim, &rules, v, &profiles, &factories, situation, &tuning).0;
        p.naval.first().copied()
    };
    let ferry = Some(index(&rules, ObjectCategory::Vehicle, "LIFT"));
    assert_eq!(first(&view, &s), ferry);
    let factory = sim.interner().get("GAWEAP").unwrap();
    view.seen.push(view::Seen {
        id: 99, owner: sim.interner().get("Americans").unwrap(),
        type_id: factory, kind: profiles.get(factory).unwrap().kind,
        cell: (20, 12), hp: 1000, on_bridge: false, cargo: vec![], invulnerable: false,
    });
    assert_eq!(first(&view, &s), Some(index(&rules, ObjectCategory::Vehicle, "PATROL")));
    s.tech_shuttle = sim.interner().get("LIFT");
    assert_eq!(first(&view, &s), Some(index(&rules, ObjectCategory::Vehicle, "PATROL")));
    s.incoming_siege = true;
    assert_eq!(first(&view, &s), ferry);
    s.incoming_siege = false;
    s.building_reserve = i32::MAX;
    assert_eq!(first(&view, &s), ferry);
    s.building_reserve = 0;
    s.island_load = sim.interner().get("GOOD");
    assert_eq!(first(&view, &s), ferry);
}

#[test]
fn a_land_route_does_not_starve_the_first_bombardment_ship() {
    let (rules, mut sim, owner) = arena(10000);
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules).unwrap();
    sim.spawn_object("GAYARD", "Russians", 12, 6, 0, &rules).unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let tuning = BrainTuning { smart_macro: true, next_gen: true, save_for_best: 50, ..Default::default() };
    let decide = |sim: &Simulation, naval_reach, building_reserve| {
        let view = view::View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        let factories = Factories::of(&view, &profiles, &rules, sim);
        let foe = enemy(sim, &profiles, "GOOD", 8);
        let situation = Situation { building_reserve, land_reach: true, naval_reach, enemy: foe.clone(), enemy_units: foe, ..Default::default() };
        plan(sim, &rules, &view, &profiles, &factories, &situation, &tuning).0
    };
    assert!(!decide(&sim, false, 0).naval_first);
    assert!(!decide(&sim, true, i32::MAX).naval_first);
    let first = decide(&sim, true, 0);
    assert!(first.naval_first);
    assert_eq!(first.naval[0], index(&rules, ObjectCategory::Vehicle, "SHELLER"));
    let mut building = sim.clone();
    let ship = sim.interner().get("SHELLER").unwrap();
    building.production_mut_for_test().factories_mut().test_enqueue_kernel(
        owner, crate::sim::production::ProductionCategory::Ship, ship, 1, 2000,
    );
    assert!(!decide(&building, true, 0).naval_first);
    sim.spawn_object("SHELLER", "Russians", 12, 12, 0, &rules).unwrap();
    assert!(!decide(&sim, true, 0).naval_first);
    for x in 13..=15 {
        sim.spawn_object("BOAT", "Russians", x, 12, 0, &rules).unwrap();
    }
    let next = decide(&sim, true, 0);
    assert_eq!(next.naval.first(), first.naval.first());
    assert_eq!(next.lead[1], 1);
    assert_eq!(decide(&sim, true, 8000).lead[1], 0);
    assert_eq!(decide(&sim, false, 0).lead[1], 0);
    // The second launcher no longer needs double its price after a
    // full screen is afloat. Do not spend its savings on more escorts.
    for x in 16..=18 {
        sim.spawn_object("BOAT", "Russians", x, 12, 0, &rules).unwrap();
    }
    crate::sim::arena_fixture::flood(&mut sim, &rules, 32,
        (0..32).flat_map(|y| (10..32).map(move |x| (x,y))));
    let more = decide(&sim, true, 8800);
    assert_eq!(more.naval.first(), first.naval.first());
    assert_eq!(more.lead[1], 1);
    let escort = index(&rules, ObjectCategory::Vehicle, "BOAT");
    assert!(!more.naval.contains(&escort));
    assert!(!decide(&sim, true, 9500).naval.contains(&escort));
}

#[test]
fn a_replacement_mcv_keeps_the_shared_queue_ahead_of_a_bombardment_ship() {
    // Enough money for either purchase, but not both. The yard has been lost.
    let (rules, mut sim, owner) = arena_with(
        3000,
        "[VehicleTypes]\n6=MCV\n[BuildingTypes]\n3=YARD\n\
         [YARD]\nStrength=600\nConstructionYard=yes\n\
         [MCV]\nStrength=300\nSpeed=6\nCost=3000\nTechLevel=1\n\
         Owner=Americans,Russians\nPrerequisite=GAWEAP\nDeploysInto=YARD\n",
    );
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules).unwrap();
    sim.spawn_object("GAYARD", "Russians", 12, 6, 0, &rules).unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = Factories::of(&view, &profiles, &rules, &sim);
    let foe = enemy(&sim, &profiles, "GOOD", 8);
    let tuning = BrainTuning {
        smart_macro: true,
        next_gen: true,
        ..Default::default()
    };
    let decide = |wants_mcv| {
        let situation = Situation {
            land_reach: true,
            naval_reach: true,
            wants_mcv,
            save_for_mcv: false,
            enemy: foe.clone(),
            enemy_units: foe.clone(),
            ..Default::default()
        };
        plan(&sim, &rules, &view, &profiles, &factories, &situation, &tuning).0
    };
    let ship = decide(false);
    assert!(ship.naval_first);
    assert_eq!(ship.naval[0], index(&rules, ObjectCategory::Vehicle, "SHELLER"));
    let rebuild = decide(true);
    assert!(!rebuild.naval_first);
    assert_eq!(rebuild.unit[0], index(&rules, ObjectCategory::Vehicle, "MCV"));
}

#[test]
fn line_guard_recruits_across_water_and_counts_the_queue() {
    let (rules, mut sim, owner) = arena_with(6000,
        "[InfantryTypes]\n1=RESERVE\n[RESERVE]\nStrength=120\nSpeed=4\nTechLevel=1\nOwner=Russians\nCost=400\n\
         Primary=PeaGun\nSecondary=Dual\nDeployer=yes\nDeployFire=yes\nUndeployDelay=-1\n\
         [Dual]\nDamage=90\nROF=30\nRange=7\nWarhead=AP\nProjectile=Multi\n[Multi]\nAG=yes\nAA=yes\n",
    );
    sim.spawn_object("GAPILE", "Russians", 6, 6, 0, &rules).unwrap();
    sim.spawn_object("GOOD", "Americans", 14, 10, 0, &rules).unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let reserve = index(&rules, ObjectCategory::Infantry, "RESERVE");
    let orders = |sim: &Simulation, building_reserve, next_gen| {
        let view = View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        let factories = Factories::of(&view, &profiles, &rules, sim);
        let situation = Situation { building_reserve, ..Default::default() };
        let tuning = BrainTuning {
            next_gen, deploy_infantry: true, home_guard_percent: 15, ..Default::default()
        };
        let plan = plan(sim, &rules, &view, &profiles, &factories, &situation, &tuning).0;
        (plan.lead[2] == 1).then(|| plan.infantry[0])
    };
    assert_eq!(orders(&sim, 0, false), None);
    assert_eq!(orders(&sim, 6000, true), None);
    assert_eq!(orders(&sim, 0, true), Some(reserve));
    let id = sim.interner().get("RESERVE").unwrap();
    for order in 1..=2 {
        assert_eq!(orders(&sim, 0, true), Some(reserve));
        sim.production_mut_for_test().factories_mut().test_enqueue_kernel(
            owner, crate::sim::production::ProductionCategory::Infantry, id, order, 400,
        );
    }
    assert_eq!(orders(&sim, 0, true), None);
}

#[test]
fn renamed_chargers_are_planned_and_sent_only_to_chargeable_buildings() {
    use crate::sim::vera_commander::army::{ArmyState, Leg, Orders, Trip, charge_defenses};
    let (rules, mut sim, owner) = arena_with(5000,
        "[BuildingTypes]\n3=RELAY\n4=TESLA\n\
         [RELAY]\nStrength=500\nOverpowerable=yes\nPrimary=PeaGun\nSecondary=BigGun\n\
         [TESLA]\nStrength=500\nOverpowerable=no\nPrimary=PeaGun\n\
         [InfantryTypes]\n1=SHK\n2=VETERAN\n3=ARC\n4=HEAVY\n5=LOCKED\n6=DEPLOYER\n7=UNARMED\n8=SAPPER\n9=BOMBER\n10=AGENT\n\
         [SHK]\nStrength=120\nTechLevel=1\nOwner=Russians\nCost=20\nPrimary=Rifle\nSecondary=Rifle\n\
         [VETERAN]\nStrength=120\nTechLevel=1\nOwner=Russians\nCost=30\nPrimary=Rifle\nSecondary=Link\nEliteSecondary=Rifle\n\
         [ARC]\nStrength=120\nSpeed=4\nTechLevel=1\nOwner=Russians\nCost=500\nPrimary=Rifle\nSecondary=Link\n\
         [HEAVY]\nStrength=120\nSpeed=4\nTechLevel=1\nOwner=Russians\nCost=800\nPrimary=Rifle\nSecondary=Link\n\
         [LOCKED]\nStrength=120\nSpeed=4\nTechLevel=-1\nOwner=Americans\nCost=1\nPrimary=Rifle\nSecondary=Link\n\
         [DEPLOYER]\nStrength=120\nSpeed=4\nTechLevel=1\nOwner=Russians\nCost=10\nPrimary=Rifle\nSecondary=Link\nDeployFire=yes\n\
         [UNARMED]\nStrength=120\nSpeed=4\nTechLevel=1\nOwner=Russians\nCost=10\nSecondary=Link\n\
         [SAPPER]\nStrength=120\nSpeed=4\nTechLevel=1\nOwner=Russians\nCost=10\nPrimary=Rifle\nSecondary=Link\nVeteranAbilities=C4\n\
         [BOMBER]\nStrength=120\nSpeed=4\nTechLevel=1\nOwner=Russians\nCost=10\nPrimary=Rifle\nSecondary=Trap\n\
         [AGENT]\nStrength=120\nSpeed=4\nTechLevel=1\nOwner=Russians\nCost=10\nPrimary=Rifle\nSecondary=Link\nInfiltrate=yes\n\
         [Trap]\nDamage=10\nRange=2\nROF=25\nProjectile=SHELL\nWarhead=Bomb\n\
         [Link]\nDamage=10\nRange=2\nROF=25\nProjectile=SHELL\nWarhead=Battery\n\
         [Warheads]\n2=Battery\n3=Bomb\n[Battery]\nElectricAssault=yes\n[Bomb]\nElectricAssault=yes\nIvanBomb=yes\n",
    );
    let profiles = Profiles::new(sim.interner(), &rules);
    let arc = index(&rules, ObjectCategory::Infantry, "ARC");
    let read = |sim: &Simulation| View::read(sim, &rules, &profiles, owner, false, false).unwrap();
    let priority = |sim: &Simulation, reserve| {
        let view = read(sim);
        let factories = Factories::of(&view, &profiles, &rules, sim);
        let situation = Situation { building_reserve: reserve, land_reach: true, ..Default::default() };
        let tuning = BrainTuning { next_gen: true, ..Default::default() };
        let plan = plan(sim, &rules, &view, &profiles, &factories, &situation, &tuning).0;
        (plan.lead[2] == 1).then(|| plan.infantry[0])
    };
    let spawn = |sim: &mut Simulation, name, x, y| {
        sim.spawn_object(name, "Russians", x, y, 0, &rules).unwrap()
    };
    spawn(&mut sim, "GAPILE", 6, 6);
    spawn(&mut sim, "TESLA", 11, 10);
    spawn(&mut sim, "VETERAN", 13, 10);
    spawn(&mut sim, "SHK", 13, 11);
    spawn(&mut sim, "DEPLOYER", 14, 10);
    spawn(&mut sim, "UNARMED", 15, 11);
    spawn(&mut sim, "SAPPER", 15, 9);
    spawn(&mut sim, "BOMBER", 16, 11);
    spawn(&mut sim, "AGENT", 16, 9);
    assert_eq!(priority(&sim, 0), None);
    let relay = spawn(&mut sim, "RELAY", 15, 10);
    assert_eq!(priority(&sim, 0), Some(arc));
    assert_eq!(priority(&sim, 5000), None);
    let first = spawn(&mut sim, "ARC", 17, 10);
    assert_eq!(priority(&sim, 0), Some(arc));
    let mut queued = sim.clone();
    let orders = queued.production_mut_for_test().factories_mut();
    let infantry = crate::sim::production::ProductionCategory::Infantry;
    orders.test_enqueue_kernel(owner, infantry, sim.interner().get("SHK").unwrap(), 1, 20);
    assert_eq!(priority(&queued, 0), Some(arc));
    queued.production_mut_for_test().factories_mut().test_enqueue_kernel(
        owner, infantry, sim.interner().get("HEAVY").unwrap(), 2, 800,
    );
    assert_eq!(priority(&queued, 0), None);
    let second = spawn(&mut sim, "HEAVY", 18, 10);
    assert_eq!(priority(&sim, 0), None);
    let passenger = spawn(&mut sim, "ARC", 16, 10);
    spawn(&mut sim, "ARC", 19, 10);

    let mut orders = Orders::new(owner, 1, 1);
    let mut state = ArmyState::default();
    state.trips.push(Trip {
        transport: 100, passengers: vec![passenger], leg: Leg::Boarding, frame: 0,
    });
    charge_defenses(&sim, &read(&sim), &profiles, &mut state, &mut orders);
    assert!(!orders.held(passenger));
    assert_eq!(state.orders.len(), 2);
    for id in [first, second] {
        assert_eq!(state.orders[&id].target, relay);
        assert!(orders.held(id));
    }
}

#[test]
fn airborne_recruits_remain_available_when_foot_infantry_must_wait() {
    for (fly, restriction, eligible) in [
        ("yes", "", true),
        ("no", "", false),
        ("yes", "LandTargeting=1", false),
        ("yes", "NavalTargeting=2", false),
    ] {
        let (rules, mut sim, owner) = arena_with(
            12000,
            &format!(
                "[InfantryTypes]\n1=LIGHT\n[LIGHT]\nStrength=150\nSpeed=8\nJumpJet={fly}\n{restriction}\nCost=600\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAPILE\nPrimary=Rifle\n"
            ),
        );
        sim.spawn_object("GAPILE", "Russians", 12, 6, 0, &rules)
            .unwrap();
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .grant_veteran_infantry();
        for x in 8..18 {
            sim.spawn_object("E1", "Russians", x, 14, 0, &rules)
                .unwrap();
        }
        let profiles = Profiles::new(sim.interner(), &rules);
        let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let factories = Factories::of(&view, &profiles, &rules, &sim);
        let buildings = enemy(&sim, &profiles, "GAWEAP", 2);
        let situation = Situation {
            enemy: buildings.clone(),
            enemy_static: buildings,
            stranded_army: 1,
            ..Situation::default()
        };
        let tuning = BrainTuning {
            next_gen: true,
            ..Default::default()
        };
        let (p, _) = plan(
            &sim, &rules, &view, &profiles, &factories, &situation, &tuning,
        );
        assert_eq!(
            p.infantry
                .contains(&index(&rules, ObjectCategory::Infantry, "LIGHT")),
            eligible,
            "{fly}, {restriction}: {:?}",
            p.infantry
        );
        if eligible {
            let mut waiting = situation;
            waiting.lift_seats = 1;
            let mut saving = tuning;
            saving.infantry_credits = 100_000;
            sim.spawn_object("GAWEAP", "Russians", 20, 6, 0, &rules)
                .unwrap();
            let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
            let factories = Factories::of(&view, &profiles, &rules, &sim);
            assert!(factories.war_factories > 0);
            let (p, _) = plan(
                &sim, &rules, &view, &profiles, &factories, &waiting, &saving,
            );
            assert!(
                !p.infantry
                    .contains(&index(&rules, ObjectCategory::Infantry, "LIGHT"))
            );
            // Keep actual seats ahead of flying recruits, even if the latter
            // score higher with the barracks promotion and the flight bonus.
            for x in [12, 14] {
                sim.spawn_object("GOOD", "Russians", x, 20, 0, &rules)
                    .unwrap();
            }
            waiting.land_reach = true;
            let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
            let factories = Factories::of(&view, &profiles, &rules, &sim);
            for threshold in [0, 50] {
                saving.save_for_best = threshold;
                let (plan, _) = plan(
                    &sim, &rules, &view, &profiles, &factories, &waiting, &saving,
                );
                assert_eq!(
                    plan.infantry,
                    vec![index(&rules, ObjectCategory::Infantry, "E1")]
                );
            }
        }
    }
}

#[test]
fn gunships_and_flying_infantry_share_one_recruitment_bonus() {
    let (rules, mut sim, owner) = arena_with(
        12000,
        "[InfantryTypes]\n1=LIGHT\n[LIGHT]\nStrength=150\nSpeed=8\nJumpJet=yes\nCost=60\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAPILE\nPrimary=Rifle\n\
         [FLYER]\nCost=60\nIsSimpleDeployer=yes\nDeployFire=yes\nSecondary=Cannon\n\
         [VehicleTypes]\n6=PLAIN\n[PLAIN]\nStrength=300\nCost=60\nSpeed=8\nJumpJet=yes\nPrimary=PeaGun\n",
    );
    sim.spawn_object("GAPILE", "Russians", 12, 6, 0, &rules)
        .unwrap();
    for x in 8..18 {
        sim.spawn_object("E1", "Russians", x, 14, 0, &rules)
            .unwrap();
    }
    for x in 6..24 {
        sim.spawn_object("LIGHT", "Russians", x, 16, 0, &rules)
            .unwrap();
        if x != 23 {
            sim.spawn_object("FLYER", "Russians", x, 18, 0, &rules)
                .unwrap();
        }
    }
    let profiles = Profiles::new(sim.interner(), &rules);
    let gunship = sim.interner().get("FLYER").unwrap();
    assert!(profiles.get(gunship).unwrap().mobile_gunship());
    let buildings = enemy(&sim, &profiles, "GAWEAP", 2);
    let mut situation = Situation {
        enemy: buildings.clone(),
        enemy_static: buildings,
        stranded_army: 1,
        ..Situation::default()
    };
    let tuning = BrainTuning {
        next_gen: true,
        kite_air: true,
        ..Default::default()
    };
    let recruits = |sim: &Simulation, situation: &Situation| {
        let view = view::View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        let factories = Factories::of(&view, &profiles, &rules, sim);
        plan(
            sim, &rules, &view, &profiles, &factories, situation, &tuning,
        )
        .0
        .infantry
        .contains(&index(&rules, ObjectCategory::Infantry, "LIGHT"))
    };
    assert!(recruits(&sim, &situation));
    situation.hold_jets = true;
    assert!(!recruits(&sim, &situation));
    situation.hold_jets = false;
    let plain = profiles.get(sim.interner().get("PLAIN").unwrap()).unwrap();
    assert!(!plain.mobile_gunship() && plain.rate_vs_buildings() > 0);
    for name in ["FLYER", "PLAIN"] {
        let mut full = sim.clone();
        full.spawn_object(name, "Russians", 23, 18, 0, &rules)
            .unwrap();
        assert!(!recruits(&full, &situation), "{name}");
    }
}

#[test]
fn an_engineer_shuttle_must_accept_its_passenger_before_purchase() {
    let (rules, mut sim, owner) = arena_with(
        12000,
        "[InfantryTypes]\n1=MECH\n2=ALT\n[ALT]\nEngineer=yes\nSize=1\nStrength=90\nSpeed=4\nCost=500\nTechLevel=1\nOwner=Russians\nPrerequisite=GAPILE\n[MECH]\nEngineer=yes\nSize=2\nStrength=100\nSpeed=4\nCost=500\nTechLevel=1\nOwner=Russians\nPrerequisite=GAPILE\n\
         [VehicleTypes]\n6=SMALL\n7=ROOMY\n8=FREIGHT\n[FREIGHT]\nStrength=300\nCost=500\nSpeed=7\nPassengers=4\nSizeLimit=3\nNaval=yes\nMovementZone=Amphibious\nOwner=Russians\nTechLevel=1\nPrerequisite=GAYARD\n\
         [SMALL]\nStrength=300\nCost=300\nSpeed=8\nPassengers=2\nSizeLimit=1\nJumpJet=yes\nMovementZone=Fly\nOwner=Russians\nTechLevel=1\nPrerequisite=GAWEAP\n\
         [ROOMY]\nStrength=300\nCost=700\nSpeed=8\nPassengers=3\nSizeLimit=3\nJumpJet=yes\nMovementZone=Fly\nOwner=Russians\nTechLevel=1\nPrerequisite=GAWEAP\n",
    );
    for (x, name) in [(5, "GAPILE"), (10, "GAWEAP"), (15, "SMALL")] {
        sim.spawn_object(name, "Russians", x, 7, 0, &rules).unwrap();
    }
    let profiles = Profiles::new(sim.interner(), &rules);
    let request = |sim: &Simulation| {
        let view = View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        let factories = Factories::of(&view, &profiles, &rules, sim);
        let roster = PlayerBuildRoster::of(sim, &rules, owner);
        let mut situation = Situation {
            land_reach: true,
            ..Default::default()
        };
        let needs_yard = crate::sim::vera_commander::army::tech_rides::request_shuttle(
            sim,
            &rules,
            &view,
            &profiles,
            &roster,
            &Default::default(),
            &factories,
            &mut situation,
        );
        assert!(!needs_yard, "a compatible lift avoids an unnecessary shipyard");
        let tuning = BrainTuning {
            next_gen: true,
            ..Default::default()
        };
        let p = plan(
            sim, &rules, &view, &profiles, &factories, &situation, &tuning,
        )
        .0;
        (situation, p)
    };
    let (needed, before) = request(&sim);
    assert!(needed.lift_wanted && !needed.wants_engineer);
    assert_eq!(
        before.unit.first(),
        Some(&index(&rules, ObjectCategory::Vehicle, "ROOMY"))
    );
    assert!(
        !before
            .unit
            .contains(&index(&rules, ObjectCategory::Vehicle, "SMALL"))
    );
    sim.spawn_object("ROOMY", "Russians", 17, 12, 0, &rules)
        .unwrap();
    let (ready, after) = request(&sim);
    assert!(ready.wants_engineer && !ready.lift_wanted);
    assert_eq!(
        after.infantry.first(),
        Some(&index(&rules, ObjectCategory::Infantry, "MECH"))
    );
    let mut emerging = sim.clone();
    let unit = emerging
        .spawn_object("MECH", "Russians", 6, 9, 0, &rules)
        .unwrap();
    let producer = View::read(&emerging, &rules, &profiles, owner, false, false)
        .unwrap()
        .own
        .iter()
        .find(|u| u.type_id == sim.interner().get("GAPILE").unwrap())
        .unwrap()
        .id;
    emerging
        .entity_mut_for_test(unit)
        .unwrap()
        .set_tether_for_test(Some(producer));
    assert!(!request(&emerging).0.wants_engineer);
    let passenger = sim.interner().get("ALT").unwrap();
    assert!(
        sim.production_mut_for_test()
            .factories_mut()
            .test_enqueue_kernel(
                owner,
                crate::sim::production::ProductionCategory::Infantry,
                passenger,
                1,
                500
            )
    );
    assert!(!request(&sim).0.wants_engineer);
}

#[test]
fn an_engineer_shuttle_only_justifies_a_yard_for_an_eligible_craft() {
    for (owner_name, level, expected) in [
        ("Russians", 1, true),
        ("Americans", 1, false),
        ("Russians", -1, false),
        ("Russians", 11, false),
    ] {
        let (rules, mut sim, owner) = arena_with(
            12000,
            &format!(
                "[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [InfantryTypes]\n1=MECH\n[MECH]\nEngineer=yes\nSize=2\nStrength=100\nSpeed=4\n\
             [VehicleTypes]\n6=FREIGHT\n[FREIGHT]\nStrength=300\nCost=500\nSpeed=7\n\
             Passengers=4\nSizeLimit=3\nNaval=yes\nMovementZone=Amphibious\n\
             Owner={owner_name}\nTechLevel={level}\nPrerequisite=GAYARD\n"
            ),
        );
        sim.spawn_object("MECH", "Russians", 6, 7, 0, &rules)
            .unwrap();
        sim.spawn_object("GAWEAP", "Russians", 12, 6, 0, &rules)
            .unwrap();
        let profiles = Profiles::new(sim.interner(), &rules);
        let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let need = crate::sim::vera_commander::army::tech_rides::request_shuttle(
            &sim,
            &rules,
            &view,
            &profiles,
            &PlayerBuildRoster::of(&sim, &rules, owner),
            &Default::default(),
            &Factories::of(&view, &profiles, &rules, &sim),
            &mut Situation::default(),
        );
        assert_eq!(need, expected, "{owner_name} {level}");
    }
}

#[test]
fn spies_cross_water_only_with_a_lift_that_accepts_the_chosen_type() {
    let (rules, mut sim, owner) = arena_with(
        4000,
        "[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [VehicleTypes]\n6=COURIER\n[COURIER]\nStrength=300\nPassengers=3\nSizeLimit=1\n\
         MovementZone=Fly\nJumpJet=yes\nSpeed=9\n\
         [InfantryTypes]\n1=LARGE\n2=SMALL\n\
         [LARGE]\nStrength=70\nCost=600\nSpeed=4\nSize=2\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\nTechLevel=1\nOwner=Russians\nPrerequisite=GAPILE\n\
         [SMALL]\nStrength=70\nCost=800\nSpeed=4\nSize=1\nAgent=yes\nInfiltrate=yes\nCanDisguise=yes\nTechLevel=1\nOwner=Russians\nPrerequisite=GAPILE\n",
    );
    sim.spawn_object("GAPILE", "Russians", 5, 7, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let pick = |sim: &Simulation| {
        let view = View::read(sim, &rules, &profiles, owner, false, true).unwrap();
        let roster = PlayerBuildRoster::of(sim, &rules, owner);
        let spy = crate::sim::vera_commander::army::insertion::spy_for_ride(
            sim,
            &rules,
            &view,
            &profiles,
            &Default::default(),
            &roster,
        )?;
        let situation = Situation {
            wants_spy: true,
            spy_passenger: Some(spy),
            ..Default::default()
        };
        let tuning = BrainTuning {
            next_gen: true,
            multi_tactics: true,
            ..Default::default()
        };
        let factories = Factories::of(&view, &profiles, &rules, sim);
        let plan = plan(
            sim, &rules, &view, &profiles, &factories, &situation, &tuning,
        )
        .0;
        plan.infantry.first().copied()
    };
    assert_eq!(pick(&sim), None);
    sim.spawn_object("COURIER", "Russians", 9, 8, 0, &rules)
        .unwrap();
    assert_eq!(
        pick(&sim),
        Some(index(&rules, ObjectCategory::Infantry, "SMALL"))
    );
}

#[test]
fn retail_specialists_yuri_production() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &data.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 23, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.intern("YuriCountry");
    let mut h = crate::sim::house_state::HouseState::new(owner, 2, Some(owner), false, 0, 10);
    h.set_difficulty_for_test(HouseDifficulty::Hard);
    h.play_ai_profile(AiProfile::Adaptive, rules, 0, 0);
    h.economy_mut().add_credits(50000);
    sim.houses_mut_for_test().register(h);
    for (i, id) in [
        "YACNST", "YAPOWR", "YABRCK", "YAREFN", "YAWEAP", "NAPSIS", "YATECH", "YAPOWR", "YAPOWR",
        "YAPOWR", "YAPOWR",
    ]
    .into_iter()
    .enumerate()
    {
        sim.spawn_object(
            id,
            "YuriCountry",
            6 + (i % 4) as u16 * 7,
            6 + (i / 4) as u16 * 7,
            0,
            rules,
        )
        .unwrap();
    }
    let profiles = model::Profiles::new(sim.interner(), rules);
    let read = |name: &str, count: u16| {
        let mut battle = sim.clone();
        for i in 0..count {
            battle
                .spawn_object(name, "Americans", 36 + i, 40, 0, rules)
                .unwrap();
        }
        let mut world = view::FrameWorldIndex::default();
        world.rebuild(&battle, rules, &profiles, true);
        let view =
            view::View::read_with_index(&battle, rules, &profiles, owner, false, false, &world)
                .unwrap();
        (battle, view)
    };
    let on = rules
        .ai_rules(AiProfile::Adaptive)
        .vera_brain_tuning()
        .unwrap();
    let mut lifter = rules.object("TELE").unwrap().clone();
    lifter.id = "MobileSupport".into();
    let can_lift = |ty: &ObjectType, name, count| {
        let (sim, view) = read(name, count);
        specialist_for_group(rules, &sim, ty, &model::Profile::of(ty, rules), &view, &profiles)
    };
    assert!(can_lift(&lifter, "MTNK", 4));
    assert!(!can_lift(&lifter, "MTNK", 3));
    assert!(!can_lift(&lifter, "E1", 12));
    let mut ordinary = rules.object("MTNK").unwrap().clone();
    ordinary.id = lifter.id.clone();
    assert!(!can_lift(&ordinary, "MTNK", 12));
    for (id, opponent, cat) in [
        ("VIRUS", "E1", ObjectCategory::Infantry),
        ("MIND", "MTNK", ObjectCategory::Vehicle),
    ] {
        let mut renamed = rules.object(id).unwrap().clone();
        renamed.id = "ModUnit".into();
        let p = model::Profile::of(&renamed, rules);
        let qualifies = |(battle, v): &(Simulation, View)| {
            specialist_for_group(rules, battle, &renamed, &p, v, &profiles)
        };
        let threshold = if cat == ObjectCategory::Infantry {
            4
        } else {
            3
        };
        assert!(!qualifies(&read(opponent, threshold - 1)));
        let group = read(opponent, threshold);
        assert!(group.1.formation_members().count() > 0);
        assert!(qualifies(&group));
        assert!(!qualifies(&read("MIND", 8)));
        let (sim, view) = read(opponent, 12);
        let factories = Factories::of(&view, &profiles, rules, &sim);
        let enemy_units = enemy(&sim, &profiles, opponent, 12);
        let situation = Situation {
            land_reach: true,
            enemy: enemy_units.clone(),
            enemy_units,
            ..Default::default()
        };
        let (plan, notes) = plan(&sim, rules, &view, &profiles, &factories, &situation, on);
        let kind = if id == "VIRUS" {
            UnitChoiceKind::Infantry
        } else {
            UnitChoiceKind::Unit
        };
        assert_eq!(plan.near[kind_slot(kind)], 1);
        let choices = if id == "VIRUS" {
            plan.infantry
        } else {
            plan.unit
        };
        assert!(
            choices.first() == Some(&index(rules, cat, id)),
            "{id} {choices:?} {notes:?}"
        );

        let mut protected = situation;
        protected.building_reserve = 50000;
        let (normal, _) = super::plan(&sim, rules, &view, &profiles, &factories, &protected, on);
        let fallback = if id == "VIRUS" {
            normal.infantry
        } else {
            normal.unit
        };
        assert_ne!(fallback.first(), Some(&index(rules, cat, id)));
    }
}

#[test]
fn specialists_require_real_targets_and_a_usable_primary() {
    let (mut rules, mut sim, owner) = arena_with(
        10000,
        "[InfantryTypes]\n1=SCOUT\n2=SECOND\n3=FAKE\n4=TOUGH\n5=RIVAL\n6=MANUAL\n7=SUBONLY\n8=IMMORTAL\n9=RESIST\n10=DRY\n\
         [IMMORTAL]\nStrength=100\nSpeed=4\nPrimary=Rifle\nImmune=yes\n\
         [RESIST]\nStrength=100\nSpeed=4\nPrimary=Rifle\nImmuneToPoison=yes\n\
         [DRY]\nStrength=100\nSpeed=4\nPrimary=Drain\n\
         [Drain]\nDamage=125\nRange=10\nROF=50\nDrainWeapon=yes\nWarhead=AP\nProjectile=SHELL\n\
         [SCOUT]\nStrength=100\nCost=600\nSpeed=4\nPrimary=LongGun\n\
         [SECOND]\nStrength=100\nCost=600\nSpeed=4\nPrimary=LongGun\nSecondary=Rifle\nLandTargeting=2\n\
         [FAKE]\nStrength=100\nCost=600\nSpeed=4\nPrimary=Scanner\nSecondary=Rifle\n\
         [TOUGH]\nStrength=126\nCost=600\nSpeed=4\nPrimary=Rifle\n\
         [MANUAL]\nStrength=100\nCost=600\nSpeed=4\nPrimary=LongGun\nCanPassiveAquire=no\nPreventAttackMove=yes\n\
         [SUBONLY]\nStrength=100\nCost=600\nSpeed=4\nPrimary=LongGun\nNavalTargeting=2\n\
         [RIVAL]\nStrength=100\nCost=600\nSpeed=4\nPrimary=LongGun\n\
         [LongGun]\nDamage=125\nROF=100\nRange=10\nWarhead=Toxic\nProjectile=SHELL\n\
         [Scanner]\nDamage=125\nROF=100\nRange=10\nWarhead=AP\nProjectile=SHELL\nNeverUse=yes\n\
         [VehicleTypes]\n6=CATCH\n7=IMMUNE\n8=CARRIER\n\
         [CARRIER]\nStrength=300\nPassengers=4\nSizeLimit=6\nSpeed=6\n\
         [BuildingTypes]\n3=FORT\n[FORT]\nStrength=300\nBunker=yes\n\
         [CATCH]\nStrength=300\nArmor=heavy\nCost=8000\nSpeed=6\nPrimary=Control\nTechLevel=1\nOwner=Russians\nPrerequisite=GAWEAP\n\
         [IMMUNE]\nStrength=100\nArmor=heavy\nSpeed=6\nImmuneToPsionics=yes\nPrimary=PeaGun\n\
         [Control]\nDamage=3\nROF=20\nRange=6\nWarhead=Psi\nProjectile=SHELL\n\
         [Warheads]\n2=Psi\n3=Toxic\n[Toxic]\nPoison=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n[Psi]\nMindControl=yes\nVerses=100%,100%,100%,100%,100%,100%,0%,0%,0%,0%,0%\n",
    );
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let read = |opponent: &str, n: u16| {
        let mut trial = sim.clone();
        for i in 0..n {
            trial
                .spawn_object(opponent, "Americans", 16 + i, 16, 0, &rules)
                .unwrap();
        }
        let mut index = view::FrameWorldIndex::default();
        index.rebuild(&trial, &rules, &profiles, true);
        let view =
            View::read_with_index(&trial, &rules, &profiles, owner, false, false, &index).unwrap();
        (trial, view)
    };
    let qualifies = |name: &str, (world, v): &(Simulation, View)| {
        let object = rules.object(name).unwrap();
        let p = profiles.get(sim.interner().get(name).unwrap()).unwrap();
        specialist_for_group(&rules, world, object, p, v, &profiles)
    };
    let empty = read("GOOD", 0);
    let tuning = BrainTuning {
        next_gen: true,
        prior_enemy: vec!["GOOD".to_owned(); 3],
        ..Default::default()
    };
    let planned = planning_enemy(&empty.1, &Memory::default(), &profiles, &tuning, &sim);
    assert_eq!(planned.units.parts().map(|(_, n, _)| n).sum::<i64>(), 300);
    assert!(!qualifies("CATCH", &empty));
    assert!(!qualifies("CATCH", &read("IMMUNE", 4)));
    assert!(!qualifies("CATCH", &read("GOOD", 2)));
    let mut tanks = read("GOOD", 3);
    assert!(qualifies("CATCH", &tanks));
    // The two plans have identical projected forces and buying power.
    // A real sighting alone should change the first factory order.
    let choose = |world: &Simulation, v: &View, reserve: i32, under_siege: bool| {
        let situation = Situation {
            land_reach: true,
            enemy: planned.whole.clone(),
            enemy_units: planned.units.clone(),
            building_reserve: reserve,
            incoming_siege: under_siege,
            ..Default::default()
        };
        let factories = Factories::of(v, &profiles, &rules, world);
        let (orders, _) = plan(world, &rules, v, &profiles, &factories, &situation, &tuning);
        orders.unit.first().copied()
    };
    let controller = Some(index(&rules, ObjectCategory::Vehicle, "CATCH"));
    assert_ne!(choose(&empty.0, &empty.1, 0, false), controller);
    assert_eq!(choose(&tanks.0, &tanks.1, 0, false), controller);
    assert_ne!(choose(&tanks.0, &tanks.1, 10000, false), controller);
    assert_ne!(choose(&tanks.0, &tanks.1, 0, true), controller);
    let mut production = tanks.0.clone();
    let category = crate::sim::production::ProductionCategory::Vehicle;
    let tank_id = sim.interner().get("GOOD").unwrap();
    let controller_id = sim.interner().get("CATCH").unwrap();
    assert!(
        production
            .production_mut_for_test()
            .factories_mut()
            .test_enqueue_kernel(owner, category, tank_id, 1, 2000)
    );
    assert_eq!(choose(&production, &tanks.1, 0, false), controller);
    production
        .production_mut_for_test()
        .factories_mut()
        .test_enqueue_kernel(owner, category, controller_id, 2, 8000);
    assert!(
        production
            .production()
            .factories()
            .holders_insertion_ordered()
            .any(|(_, f)| f.queue().iter().any(|q| q.type_id == controller_id))
    );
    assert_ne!(choose(&production, &tanks.1, 0, false), controller);
    let mut active = tanks.0.clone();
    assert!(
        active
            .production_mut_for_test()
            .factories_mut()
            .test_enqueue_kernel(owner, category, controller_id, 1, 8000)
    );
    assert_ne!(choose(&active, &tanks.1, 0, false), controller);
    // A loaded specialist is absent from the field survey but still owned.
    let mut loaded = tanks.0.clone();
    let rider = loaded
        .spawn_object("CATCH", "Russians", 11, 10, 0, &rules)
        .unwrap();
    let transport = loaded
        .spawn_object("CARRIER", "Russians", 13, 10, 0, &rules)
        .unwrap();
    crate::sim::commander_bridge::fixtures::set_inside_transport(
        loaded.entity_mut_for_test(rider).unwrap(),
        transport,
        false,
    );
    loaded
        .entities_mut_for_test()
        .status_mut(rider)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    let hidden = View::read(&loaded, &rules, &profiles, owner, false, false).unwrap();
    assert!(hidden.own.iter().all(|u| u.id != rider));
    assert!(crate::sim::commander_bridge::owns_or_ordered(
        &loaded.houses()[&owner],
        loaded.production(),
        rules.object("CATCH").unwrap(),
        controller_id
    ));
    assert_ne!(choose(&loaded, &hidden, 0, false), controller);

    // These contacts share a type, but one of the grouped vehicles
    // cannot be captured. Its neighbors alone are below the threshold.
    let member = tanks.1.formation_members().next().unwrap().id;
    let existing = tanks
        .0
        .spawn_object("CATCH", "Americans", 10, 24, 0, &rules)
        .unwrap();
    let fort = tanks
        .0
        .spawn_object("FORT", "Americans", 21, 24, 0, &rules)
        .unwrap();
    tanks
        .0
        .entity_mut_for_test(member)
        .unwrap()
        .seldom
        .mind_control
        .set_controller_for_test(Some(existing));
    assert!(!qualifies("CATCH", &tanks));
    let target = tanks.0.entity_mut_for_test(member).unwrap();
    target.seldom.mind_control.set_controller_for_test(None);
    target.bunker.install_in(fort);
    assert!(!qualifies("CATCH", &tanks));
    tanks
        .0
        .entity_mut_for_test(member)
        .unwrap()
        .bunker
        .leave_bunker();
    assert!(qualifies("CATCH", &tanks));
    tanks.1.seen[0].invulnerable = true;
    assert!(!qualifies("CATCH", &tanks));
    let group = read("E1", 4);
    assert!(qualifies("SCOUT", &group));
    assert!(!qualifies("SECOND", &group));
    assert!(!qualifies("FAKE", &group));
    assert!(!qualifies("MANUAL", &group));
    assert!(!qualifies("SUBONLY", &group));
    assert!(!qualifies("SCOUT", &read("TOUGH", 4)));
    assert!(!qualifies("SCOUT", &read("RIVAL", 4)));
    assert!(!qualifies("SCOUT", &read("IMMORTAL", 4)));
    assert!(!qualifies("SCOUT", &read("RESIST", 4)));
    assert!(!qualifies("DRY", &group));

    // RA2 gives this same weapon a single capture link.
    tanks.1.seen[0].invulnerable = false;
    rules.set_ra2_for_test(true);
    let control = rules.object("CATCH").unwrap();
    let profile = profiles.get(controller_id).unwrap();
    assert!(!specialist_for_group(
        &rules, &tanks.0, control, profile, &tanks.1, &profiles
    ));
}

#[test]
fn spy_lab_rewards_need_a_real_unlock_and_budget_room_for_each_copy() {
    use crate::sim::commander_bridge::{fixtures::steal_lab, raider_room};
    let (rules, mut sim, owner) = arena_with(
        18000,
        "[InfantryTypes]\n1=RAIDER\n2=AGENT\n3=ORDINARY\n\
         [RAIDER]\nStrength=125\nCost=200\nSpeed=4\nTechLevel=1\nOwner=Russians\nPrerequisite=GAPILE\nPrimary=Rifle\nRequiresStolenAlliedTech=yes\nTeleporter=yes\nLocomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n\
         [AGENT]\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nStrength=125\nPrimary=Rifle\nRequiresStolenAlliedTech=yes\n\
         [ORDINARY]\nStrength=125\nPrimary=Rifle\nLocomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n\
         [BuildingTypes]\n3=CLONE\n4=LAB\n[CLONE]\nCloning=yes\nStrength=500\n[LAB]\nAIBasePlanningSide=0\nStrength=600\n",
    );
    sim.spawn_object("GAPILE", "Russians", 10, 12, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let room = |s: &Simulation, name: &str| {
        raider_room(
            &rules,
            &s.houses()[&owner],
            s.entities(),
            s.interner(),
            s.production(),
            rules.object(name).unwrap(),
        )
    };
    let id = index(&rules, ObjectCategory::Infantry, "RAIDER");
    let list = |s: &Simulation, land_reach| {
        let view = View::read(s, &rules, &profiles, owner, false, false).unwrap();
        let factories = Factories::of(&view, &profiles, &rules, s);
        let situation = Situation {
            land_reach,
            stranded_army: 1,
            enemy: enemy(s, &profiles, "E1", 12),
            ..Default::default()
        };
        plan(
            s,
            &rules,
            &view,
            &profiles,
            &factories,
            &situation,
            &BrainTuning {
                next_gen: true,
                ..Default::default()
            },
        )
        .0
        .infantry
    };
    assert!(!list(&sim, true).contains(&id));
    steal_lab(
        sim.houses_mut_for_test().get_mut(&owner).unwrap(),
        rules.object("LAB").unwrap(),
    );
    assert_eq!(list(&sim, true).first(), Some(&id));
    let mut island = sim.clone();
    island.spawn_object("GOOD", "Russians", 15, 14, 0, &rules).unwrap();
    assert_eq!(list(&island, false).first(), Some(&id));
    let mut cloned = sim.clone();
    cloned
        .spawn_object("CLONE", "Russians", 18, 18, 0, &rules)
        .unwrap();
    assert!(room(&cloned, "RAIDER"));
    let mut twice = cloned.clone();
    twice
        .spawn_object("CLONE", "Russians", 22, 18, 0, &rules)
        .unwrap();
    assert!(
        room(&twice, "RAIDER"),
        "a second vat still allows the first raider"
    );
    twice
        .spawn_object("RAIDER", "Russians", 10, 17, 0, &rules)
        .unwrap();
    assert!(!room(&twice, "RAIDER"));
    cloned
        .spawn_object("RAIDER", "Russians", 10, 17, 0, &rules)
        .unwrap();
    assert!(!room(&cloned, "RAIDER"));
    for x in [13, 15] {
        assert!(room(&sim, "RAIDER"));
        for (y, name) in [(13, "RAIDER"), (15, "ORDINARY"), (17, "AGENT")] {
            sim.spawn_object(name, "Russians", x, y, 0, &rules).unwrap();
        }
    }
    assert!(!room(&sim, "RAIDER"));
    assert!(!list(&sim, true).contains(&id));
    assert!(room(&sim, "ORDINARY") && room(&sim, "AGENT"));
}

#[test]
fn spy_bonuses_need_the_same_usable_weapon_and_a_trainable_vehicle() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else {
        return;
    };
    let rules = &retail.rules;
    for name in ["MGTK", "SREF"] {
        let mut ty = rules.object(name).unwrap().clone();
        let p = Profile::of(&ty, rules);
        assert_eq!(trained_vehicle(100, &ty, &p), 200, "{name}");
        ty.trainable = false;
        assert_eq!(trained_vehicle(100, &ty, &p), 100);
    }
    let mut unit = rules.object("CCOMAND").unwrap().clone();
    let aa = rules
        .type_array_ids(ObjectCategory::Building)
        .iter()
        .filter_map(|id| rules.object(id)?.primary())
        .find(|&name| {
            rules.weapon(name).is_some_and(|w| {
                w.damage > 0
                    && w.projectile
                        .as_deref()
                        .and_then(|name| rules.projectile(name))
                        .is_some_and(|p| p.aa && !p.ag)
            })
        })
        .unwrap();
    unit.weapon_list[0] = Some(aa.to_owned());
    unit.weapon_list[1] = rules.object("CIVAN").unwrap().primary().map(str::to_owned);
    let gun = super::super::model::raid_weapon(&unit, rules).unwrap();
    assert!(rules.weapon_warhead(gun).unwrap().ivan_bomb);
    unit.land_targeting = 1;
    assert!(super::super::model::raid_weapon(&unit, rules).is_none());
}

#[test]
fn specialist_uses_ares_enemy_and_relative_damage_rules() {
    let qualifies = |settings: &str, ares: bool| {
        let (mut rules, mut sim, owner) = {
            let _read = crate::rules::ares_switch::read_ares_way(true);
            arena_with(
                5000,
                &format!(
                    "[InfantryTypes]\n1=RANGER\n\
                 [RANGER]\nStrength=90\nCost=700\nSpeed=4\nPrimary=Scope\n\
                 [Scope]\nDamage=125\nRange=10\nROF=60\nProjectile=SHELL\nWarhead=Round\n\
                 [Warheads]\n2=Round\n\
                 [Round]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{settings}\n"
                ),
            )
        };
        rules.set_ares_for_test(ares);
        sim.spawn_object("GAPILE", "Russians", 6, 6, 0, &rules)
            .unwrap();
        for i in 0..4 {
            sim.spawn_object("E1", "Americans", 16 + i, 16, 0, &rules)
                .unwrap();
        }
        let profiles = Profiles::new(sim.interner(), &rules);
        let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let object = rules.object("RANGER").unwrap();
        let profile = profiles.get(sim.interner().get("RANGER").unwrap()).unwrap();
        specialist_for_group(&rules, &sim, object, profile, &view, &profiles)
    };
    let weak = "RelativeDamage=yes\nRelativeDamage.Infantry=20";
    for keys in [
        "AffectsEnemies=no",
        weak,
        "RelativeDamage=yes\nRelativeDamage.Infantry=0",
    ] {
        assert!(qualifies(keys, false), "{keys}");
        assert!(!qualifies(keys, true), "{keys}");
    }
    assert!(qualifies("AffectsEnemies=yes", true));
    assert!(qualifies(
        "RelativeDamage=yes\nRelativeDamage.Infantry=100",
        true
    ));
}

#[test]
fn a_separate_yard_promotes_the_available_long_range_gun_after_a_rules_change() {
    let (rules, mut sim, owner) = arena_with(10000, "[General]\nNPatch=yes\n\
        [SHELLER]\nPrimary=PeaGun\n[VehicleTypes]\n6=NEW_HULL\n\
        [NEW_HULL]\nStrength=600\nCost=2000\nSpeed=5\nNaval=yes\nMovementZone=Water\n\
        TechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAYARD\nPrimary=Cannon\n");
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules).unwrap();
    sim.spawn_object("GAYARD", "Russians", 12, 6, 0, &rules).unwrap();
    sim.spawn_object("SHELLER", "Russians", 12, 12, 0, &rules).unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let view = view::View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
    let factories = Factories::of(&view, &profiles, &rules, &sim);
    let foe = enemy(&sim, &profiles, "GOOD", 8);
    let situation = Situation {
        naval_reach: true, land_reach: true, enemy: foe.clone(),
        enemy_units: foe, ..Default::default()
    };
    let tuning = BrainTuning { next_gen: true, ..Default::default() };
    let result = plan(&sim, &rules, &view, &profiles, &factories, &situation, &tuning).0;
    assert_eq!(result.lead[1], 1);
    assert_eq!(result.naval[0], index(&rules, ObjectCategory::Vehicle, "NEW_HULL"));
}

#[test]
fn spare_carriers_lose_priority_until_ground_armor_catches_up() {
    assert_eq!(balance_armor(1, 0, true, false), 100);
    assert!(balance_armor(8, 4, true, false) < 100);
    assert!(balance_armor(8, 4, false, true) > 100);
    assert_eq!(balance_armor(8, 4, false, false), 100);
}

#[test]
fn armor_mix_follows_the_effective_vehicle_capabilities() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx")
    else { return };
    let rules = &data.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 23, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let profiles = model::Profiles::new(sim.interner(), rules);
    let id = |name| sim.interner().get(name).unwrap();
    let mut support = profiles.get(id("FV")).unwrap().clone();
    assert!(gun_carrier(&support));
    support.hits_air = false;
    assert!(!gun_carrier(&support));
    let profile = profiles.get(id("MGTK")).unwrap();
    let mut unit = sim.interner().object_type(id("MGTK"), rules).unwrap().clone();
    unit.id = "AmbushCopy".into();
    assert!(ambush_vehicle(profile, &unit));
    unit.disguise_when_still = false;
    assert!(!ambush_vehicle(profile, &unit));
    assert!(line_vehicle(profiles.get(id("MTNK")).unwrap()));
}

#[test]
fn nearby_wings_count_together_but_distant_rivals_do_not() {
    assert_eq!(air_pressure(8000,8000,0),8000);
    assert_eq!(air_pressure(8000,2000,0),3200);
    assert_eq!(air_pressure(8000,2000,6000),6000);
}

#[test]
fn two_siege_signals_keep_the_stronger_weight_once() {
    for (defenses, expected) in [(3500, 200), (5000, 220)] {
        let weighted = siege_weight(defenses, 10);
        assert_eq!(siege_opportunity(weighted, weighted), expected);
    }
    assert_eq!(siege_opportunity(150, 100), 300);
    assert_eq!(siege_opportunity(270, 135), 400);
    assert_eq!(siege_opportunity(330, 220), 330);
    assert_eq!(siege_weight(5000, 32), 150);
}

#[test]
fn an_ambush_is_a_close_option_only_against_a_vulnerable_shorter_gun() {
    let (rules, sim, _) = arena_with(
        5000,
        "[VehicleTypes]\n6=HiddenGun\n[HiddenGun]\nStrength=200\nSpeed=5\n\
         Primary=BigGun\nDisguiseWhenStill=yes\n",
    );
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let id = |name| sim.interner().get(name).unwrap();
    let p = profiles.get(id("HiddenGun")).unwrap();
    let mut ty = rules.object("HiddenGun").unwrap().clone();
    assert!(ambush_vehicle(p, &ty));
    ty.disguise_when_still = false;
    assert!(!ambush_vehicle(p, &ty));
    let short = profiles.get(id("CHEAP")).unwrap();
    assert!(ambush_target(p, short));
    assert!(!ambush_target(p, profiles.get(id("GOOD")).unwrap()));
    let mut ineffective = p.clone();
    ineffective.vs_ground[short.armor] = 0;
    ineffective.vs_plain[short.armor] = 0;
    assert!(!ambush_target(&ineffective, short));
    assert_eq!(ambush_choice(0, 101), 0);
    assert_eq!(ambush_choice(1, 101), 91);
    assert_eq!(ambush_choice(122, 101), 122);
}

#[test]
fn an_ambusher_cannot_borrow_range_from_an_ineffective_rifle() {
    let (rules, sim, _) = arena_with(
        5000,
        "[VehicleTypes]\n6=SplitGun\n[SplitGun]\nStrength=200\nSpeed=5\n\
         Primary=PeaGun\nSecondary=LongRifle\nDisguiseWhenStill=yes\n\
         [LongRifle]\nDamage=50\nROF=30\nRange=9\nWarhead=SA\nProjectile=SHELL\n",
    );
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let get = |name| profiles.get(sim.interner().get(name).unwrap()).unwrap();
    let gun = get("SplitGun");
    let tank = get("GOOD");
    assert_eq!(gun.ground_range, 9);
    assert_eq!(gun.damaging_range[tank.armor], 4);
    assert!(gun.rate_vs(tank) > 0);
    assert!(!ambush_target(gun, tank));
}

#[test]
fn a_spy_can_request_a_compatible_lift_across_water_before_one_exists() {
    let (rules, mut sim, owner) = arena_with(
        12000,
        "[Americans]\nSide=GDI\n[Russians]\nSide=Nod\n[InfantryTypes]\n1=RIDER\n2=MECHANIC\n3=SMALLER\n[SMALLER]\nAgent=yes\nCanDisguise=yes\nInfiltrate=yes\nSize=1\nStrength=100\nSpeed=4\nCost=500\nTechLevel=1\nOwner=Russians\nPrerequisite=GAPILE\n[RIDER]\nAgent=yes\nCanDisguise=yes\nInfiltrate=yes\nSize=2\nStrength=100\nSpeed=4\nCost=1000\nTechLevel=1\nOwner=Russians\nPrerequisite=GAPILE\n\
         [MECHANIC]\nEngineer=yes\nSize=1\nStrength=100\nSpeed=4\nCost=500\nTechLevel=1\nOwner=Russians\nPrerequisite=GAPILE\n\
         [GAWEAP]\nSpyable=yes\nCapturable=yes\n\
         [VehicleTypes]\n6=SMALL\n7=ROOMY\n8=VAN\n\
         [VAN]\nStrength=200\nCost=300\nSpeed=8\nPassengers=1\nSizeLimit=2\nOwner=Russians\nTechLevel=1\nPrerequisite=GAWEAP\n\
         [SMALL]\nStrength=300\nCost=300\nSpeed=8\nPassengers=2\nSizeLimit=1\nJumpJet=yes\nMovementZone=Fly\nOwner=Russians\nTechLevel=1\nPrerequisite=GAWEAP\n\
         [ROOMY]\nStrength=300\nCost=700\nSpeed=8\nPassengers=3\nSizeLimit=3\nJumpJet=yes\nMovementZone=Fly\nOwner=Russians\nTechLevel=1\nPrerequisite=GAWEAP\n",
    );
    for (x, name) in [(5, "GAPILE"), (10, "GAWEAP"), (12, "SMALL")] {
        sim.spawn_object(name, "Russians", x, 7, 0, &rules).unwrap();
    }
    sim.spawn_object("GAWEAP", "Americans", 26, 15, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let request = |sim: &Simulation, spy| {
        let mut view = View::read(sim, &rules, &profiles, owner, true, true).unwrap();
        view.base_center = (6, 7);
        view.map_size = (32, 32);
        let factories = Factories::of(&view, &profiles, &rules, sim);
        let roster = PlayerBuildRoster::of(sim, &rules, owner);
        let id = crate::sim::vera_commander::army::insertion::request_carrier(
            sim,
            &rules,
            &view,
            &profiles,
            &Default::default(),
            &roster,
            spy,
        )?;
        let situation = Situation {
            raid_carrier: Some(id),
            ..Default::default()
        };
        let tuning = BrainTuning {
            next_gen: true,
            multi_tactics: true,
            ..Default::default()
        };
        let result = plan(
            sim, &rules, &view, &profiles, &factories, &situation, &tuning,
        )
        .0;
        assert_eq!(
            result.unit.first(),
            Some(&index(
                &rules,
                ObjectCategory::Vehicle,
                sim.interner().resolve(id)
            ))
        );
        Some(sim.interner().resolve(id).to_string())
    };
    assert_eq!(request(&sim, true), None);
    assert_eq!(request(&sim, false).as_deref(), Some("VAN"));
    sim.spawn_object("VAN", "Russians", 9, 9, 0, &rules).unwrap();
    let guard = sim.spawn_object("CHEAP","Americans",15,10,0,&rules).unwrap();
    assert_eq!(request(&sim,true).as_deref(),Some("ROOMY"));
    sim.despawn_entity_for_test(guard);
    crate::sim::arena_fixture::flood(&mut sim, &rules, 32, (0..32).map(|y| (16, y)));
    assert_eq!(request(&sim, false), None);
    assert_eq!(request(&sim, true).as_deref(), Some("ROOMY"));
    sim.spawn_object("ROOMY", "Russians", 12, 9, 0, &rules)
        .unwrap();
    assert_eq!(request(&sim, true), None);
}

#[test]
fn spy_prefers_training_then_the_lab_that_unlocks_a_buildable_raider() {
    use super::super::army::rewards::{follow_up, score};
    let (rules, mut sim, owner) = arena_with(18000,
        "[SKY]\nAA=yes\nAG=no\n[AirGun]\nDamage=80\nROF=5\nRange=6\nProjectile=SKY\nWarhead=SA\n[GAPILE]\nOwner=Russians\n[AI]\nBuildTech=ALPHA,BETA,GAMMA\n\
         [BuildingTypes]\n3=ALPHA\n4=BETA\n5=GAMMA\n\
         [ALPHA]\nAIBasePlanningSide=0\n[BETA]\nAIBasePlanningSide=1\n[GAMMA]\nAIBasePlanningSide=2\n\
         [InfantryTypes]\n1=RAIDER\n2=WALKER\n3=FOREIGN\n4=DISABLED\n\
         [RAIDER]\nStrength=125\nCost=200\nSpeed=4\nTechLevel=1\nOwner=Russians\nPrerequisite=GAPILE\nPrimary=AirGun\nSecondary=Rifle\nRequiresStolenSovietTech=yes\nTeleporter=yes\nLocomotor={4A582747-9839-11d1-B709-00A024DDAFD1}\n\
         [WALKER]\nStrength=125\nCost=200\nSpeed=4\nTechLevel=1\nOwner=Russians\nPrerequisite=GAPILE\nPrimary=Rifle\nRequiresStolenAlliedTech=yes\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [FOREIGN]\nStrength=125\nCost=200\nSpeed=4\nTechLevel=1\nOwner=Americans\nRequiredHouses=Americans\nPrerequisite=GAPILE\nPrimary=Rifle\nRequiresStolenThirdTech=yes\n\
         [DISABLED]\nStrength=125\nCost=200\nSpeed=4\nTechLevel=-1\nOwner=Russians\nPrerequisite=GAPILE\nPrimary=Rifle\nRequiresStolenThirdTech=yes\n");
    let rival = sim.interner().get("Americans").unwrap();
    let rank = |s: &Simulation, name: &str, d| {
        score(s, &rules, owner, rival, rules.object(name).unwrap(), false, d)
    };
    assert_eq!(rank(&sim,"BETA",0), None);
    sim.spawn_object("GAPILE","Russians",10,12,0,&rules).unwrap();
    let raid = rank(&sim,"BETA",0).unwrap();
    assert!(rank(&sim,"GAWEAP",100).unwrap() > raid);
    assert!(rank(&sim,"GAPILE",100).unwrap() > raid);
    assert!(rank(&sim,"BETA",100).unwrap() > rank(&sim,"ALPHA",1).unwrap());
    assert_eq!(rank(&sim,"GAMMA",1),None);
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.grant_veteran_infantry();
    house.grant_veteran_units();
    assert_eq!(rank(&sim,"GAPILE",1),None);
    assert_eq!(rank(&sim,"GAWEAP",1),None);
    assert!(follow_up(&sim,&rules,owner,rules.object("BETA").unwrap()));
    assert_eq!(rank(&sim,"BETA",0),Some(raid));
}

#[test]
fn spy_retail_lab_rewards_follow_the_unlocked_weapon() {
    use super::super::army::rewards::score;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("amazon.mmx") else {return};
    let rules = &retail.rules;
    let mut sim = rival_arena(rules, 42);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner().get("Americans").unwrap();
    let victim = sim.interner().get("Russians").unwrap();
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive,rules,0,0);
    sim.spawn_object("GAPILE","Americans",8,8,0,rules).unwrap();
    let rank = |id: &str| score(&sim,rules,owner,victim,rules.object(id).unwrap(),false,25);
    let raid = rank("GATECH").unwrap();
    assert!(rank("GAPILE").unwrap()>raid && rank("GAWEAP").unwrap()>raid);
    assert!(raid>rank("YATECH").unwrap());
    assert!(rank("YATECH").unwrap()>rank("NATECH").unwrap());
}

#[test]
fn unit_supply_counts_the_queue_and_factory_exit_but_not_an_occupied_vehicle() {
    use super::super::supply;
    use crate::sim::production::ProductionCategory;
    let (rules, mut sim, owner) = arena_with(12000, "");
    let factory = sim
        .spawn_object("GAWEAP", "Russians", 8, 7, 0, &rules)
        .unwrap();
    let bay = sim
        .spawn_object("GAYARD", "Russians", 13, 7, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object("GOOD", "Russians", 9, 10, 0, &rules)
        .unwrap();
    let tank_type = sim.interner().get("GOOD").unwrap();
    let other = sim.interner().get("CHEAP").unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let count = |sim: &Simulation| {
        let view = View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        let total = supply::supplied(sim, &view, &profiles, |_| true)
            .filter(|&id| id == tank_type)
            .count();
        let leaving = supply::leaving(sim, &view, &profiles, view.unit(tank).unwrap());
        (total, leaving)
    };
    assert_eq!(count(&sim), (1, false));
    sim.entity_mut_for_test(tank)
        .unwrap()
        .set_tether_for_test(Some(factory));
    assert_eq!(count(&sim), (1, true));
    let queues = sim.production_mut_for_test().factories_mut();
    queues.test_enqueue_kernel(owner, ProductionCategory::Vehicle, other, 1, 500);
    queues.test_enqueue_kernel(owner, ProductionCategory::Vehicle, tank_type, 2, 600);
    assert_eq!(count(&sim), (2, true));
    sim.entity_mut_for_test(tank)
        .unwrap()
        .set_tether_for_test(Some(bay));
    assert_eq!(count(&sim), (1, false));
    sim.entity_mut_for_test(tank)
        .unwrap()
        .set_tether_for_test(None);
    assert_eq!(count(&sim), (2, false));
}

#[test]
fn a_ship_at_a_repair_berth_is_not_a_new_recruit() {
    use super::super::supply;
    let (rules, mut sim, owner) = arena_with(12000, "");
    let yard = sim
        .spawn_object("GAYARD", "Russians", 13, 7, 0, &rules)
        .unwrap();
    let ship = sim
        .spawn_object("BOAT", "Russians", 13, 11, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    for contact in [None, Some(yard), None] {
        sim.entity_mut_for_test(ship)
            .unwrap()
            .set_tether_for_test(contact);
        let view = View::read(&sim, &rules, &profiles, owner, false, false).unwrap();
        let u = view.unit(ship).unwrap();
        assert!(!supply::leaving(&sim, &view, &profiles, u));
        assert_eq!(
            supply::for_demand(&sim, &view, &profiles, u),
            contact.is_none()
        );
    }
}

#[test]
fn a_flying_vehicle_waits_for_factory_release_and_only_ferries_cover_ferry_orders() {
    use super::super::supply;
    use crate::sim::production::ProductionCategory;
    let (rules, mut sim, owner) = arena_with(
        12000,
        "[VehicleTypes]\n6=FREIGHT\n7=AIRLIFT\n\
         [FREIGHT]\nStrength=300\nSpeed=7\nPassengers=6\nSizeLimit=3\nNaval=yes\nMovementZone=Amphibious\n\
         [AIRLIFT]\nStrength=300\nSpeed=8\nJumpJet=yes\nPassengers=5\nSizeLimit=2\n",
    );
    let factory = sim
        .spawn_object("GAWEAP", "Russians", 8, 7, 0, &rules)
        .unwrap();
    let aircraft = sim
        .spawn_object("AIRLIFT", "Russians", 10, 11, 0, &rules)
        .unwrap();
    let profiles = Profiles::new(sim.interner(), &rules);
    let read = |sim: &Simulation| View::read(sim, &rules, &profiles, owner, false, false).unwrap();
    sim.entity_mut_for_test(aircraft)
        .unwrap()
        .set_tether_for_test(Some(factory));
    let view = read(&sim);
    let u = view.unit(aircraft).unwrap();
    assert!(profiles.get(u.type_id).unwrap().flies);
    assert!(u.docked && supply::leaving(&sim, &view, &profiles, u));
    sim.entity_mut_for_test(aircraft)
        .unwrap()
        .set_tether_for_test(None);
    assert!(!read(&sim).unit(aircraft).unwrap().docked);
    let ship = sim.interner().get("BOAT").unwrap();
    let ferry = sim.interner().get("FREIGHT").unwrap();
    let orders = sim.production_mut_for_test().factories_mut();
    orders.test_enqueue_kernel(owner, ProductionCategory::Ship, ship, 1, 500);
    orders.test_enqueue_kernel(owner, ProductionCategory::Ship, ferry, 2, 700);
    orders.test_enqueue_kernel(owner, ProductionCategory::Vehicle, u.type_id, 3, 700);
    let view = read(&sim);
    assert_eq!(
        supply::pending_ferries(&sim, &view, &profiles).collect::<Vec<_>>(),
        vec![ferry]
    );
    assert!(!view.own.iter().any(|u| u.type_id == ferry));
}

#[test]
fn shore_support_follows_the_equipped_weapon_and_surface_targeting() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let sub = model::Profile::of(rules.object("BSUB").unwrap(), rules);
    for (name, role) in [("TELE", ShoreRole::Lift), ("DISK", ShoreRole::Air), ("YTNK", ShoreRole::Screen)] {
        let mut unit = rules.object(name).unwrap().clone();
        unit.id = "CoastalVariant".into();
        assert!(shore_role(rules, &unit, &model::Profile::of(&unit, rules), &sub) == Some(role), "{name}");
        unit.naval_targeting = 6;
        assert!(shore_role(rules, &unit, &model::Profile::of(&unit, rules), &sub).is_none());
    }
}
