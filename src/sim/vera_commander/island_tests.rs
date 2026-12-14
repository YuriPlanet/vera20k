//! `StrandedArmy=`: with no way over the water for its land units, VERA AI
//! keeps building land units to guard its home.

use super::*;
use crate::rules::object_type::ObjectCategory;
use crate::rules::vera_ai::AiProfile;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::commander_state::CommanderState;
use crate::sim::house_state::HouseDifficulty;

/// A war factory, a construction yard and a naval yard; a tank worth 2000
/// and a hover tank that crosses the water by itself.
fn arena() -> (RuleSet, Simulation, InternedId) {
    let ini = clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SHELL]\nAG=yes\n\
         [BigGun]\nDamage=400\nROF=40\nRange=6\nWarhead=AP\nProjectile=SHELL\n\
         [PeaGun]\nDamage=5\nROF=60\nRange=4\nWarhead=AP\nProjectile=SHELL\n\
         [VehicleTypes]\n0=GOOD\n1=HOVER\n\
         [GOOD]\nStrength=1000\nArmor=heavy\nSight=8\nCost=2000\nSpeed=6\nSize=3\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAWEAP\nPrimary=BigGun\n\
         [HOVER]\nStrength=300\nCost=700\nSpeed=6\nSize=3\nMovementZone=AmphibiousCrusher\nTechLevel=1\nOwner=Americans,Russians\nPrerequisite=GAWEAP\nPrimary=PeaGun\n\
         [InfantryTypes]\n\
         [BuildingTypes]\n0=GAWEAP\n1=GACNST\n2=GAYARD\n\
         [GAWEAP]\nStrength=1000\nCost=2000\nFactory=UnitType\nTechLevel=1\nOwner=Americans,Russians\n\
         [GACNST]\nStrength=1000\nCost=3000\nConstructionYard=yes\nFactory=BuildingType\nTechLevel=1\nOwner=Americans,Russians\n\
         [GAYARD]\nStrength=1000\nCost=1000\nNaval=yes\nFactory=UnitType\nTechLevel=1\nOwner=Americans,Russians\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = rival_arena(&rules, 31);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        house.economy_mut().add_credits(50_000);
    }
    (rules, sim, owner)
}

#[test]
fn stranded_only_without_any_way_over_the_water() {
    let on = BrainTuning {
        stranded_army: 15000,
        ..BrainTuning::default()
    };
    assert_eq!(stranded_army(&on, false, 0, false, false), 15000);
    // A land way, a naval yard for transports, a construction yard to build
    // one or a vehicle that deploys into one: not stranded.
    assert_eq!(stranded_army(&on, true, 0, false, false), 0);
    assert_eq!(stranded_army(&on, false, 1, false, false), 0);
    assert_eq!(stranded_army(&on, false, 0, true, false), 0);
    assert_eq!(stranded_army(&on, false, 0, false, true), 0);
    // Off: never.
    assert_eq!(
        stranded_army(&BrainTuning::default(), false, 0, false, false),
        0
    );
    let mut situation = production::Situation::default();
    assert_eq!(
        production::home_army_most(&situation),
        production::FERRY_ARMY
    );
    situation.stranded_army = 15000;
    assert_eq!(production::home_army_most(&situation), 15000);
}

/// A house left with a war factory on an island, its army worth 8000: with
/// the key off its war factory builds only the hover tank that crosses the
/// water by itself; with it on, tanks to guard its home until its army is
/// worth `StrandedArmy=`. With a construction yard (it may build a naval
/// yard) it stops at 6000 as before.
#[test]
fn a_stranded_house_builds_land_units_to_guard_its_home() {
    let (rules, mut sim, owner) = arena();
    sim.spawn_object("GAWEAP", "Russians", 6, 6, 0, &rules)
        .unwrap();
    for i in 0..4 {
        sim.spawn_object("GOOD", "Russians", 6 + i, 12, 0, &rules)
            .unwrap();
    }
    sim.spawn_object("GAWEAP", "Americans", 28, 28, 0, &rules)
        .unwrap();
    let profiles = model::Profiles::new(sim.interner(), &rules);
    let good = rules
        .type_array_index(ObjectCategory::Vehicle, "GOOD")
        .unwrap();
    let hover = rules
        .type_array_index(ObjectCategory::Vehicle, "HOVER")
        .unwrap();
    let run = |sim: &Simulation, tuning: &BrainTuning| {
        let mut state = CommanderState::default();
        // Settle where the enemy base is, then say it lies over the water.
        let _ = think(
            sim,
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
            sim,
            &rules,
            &profiles,
            tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        assert_eq!(state.army.land_reach, Some(false));
        state.plan
    };
    let on = BrainTuning {
        stranded_army: 15000,
        ..BrainTuning::default()
    };
    let off = run(&sim, &BrainTuning::default());
    assert!(off.unit.contains(&hover), "{off:?}");
    assert!(
        !off.unit.contains(&good),
        "off: no land units past 6000: {off:?}"
    );
    let stranded = run(&sim, &on);
    assert!(
        stranded.unit.contains(&good),
        "on: tanks to guard its home: {stranded:?}"
    );
    // Past StrandedArmy= it stops again.
    let small = BrainTuning {
        stranded_army: 7000,
        ..BrainTuning::default()
    };
    assert!(!run(&sim, &small).unit.contains(&good));
    // A construction yard may still build it a naval yard: as before.
    sim.spawn_object("GACNST", "Russians", 14, 6, 0, &rules)
        .unwrap();
    let with_yard = run(&sim, &on);
    assert!(
        !with_yard.unit.contains(&good),
        "with a construction yard it stops at 6000: {with_yard:?}"
    );
}
